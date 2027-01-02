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
/** Where the box at `at` stands once changed, and where one at `back` in what it became stands once undone. */
const bothWays = (body, change, at, back) => {
  const was = docxOf(`${body}${section(11906, 16838)}`, Buffer.alloc(0), true);
  const [a, b] = [docOf(was), docOf(change(was))];
  return [boxFollowed(a, b, { block: at }), boxFollowed(b, a, { block: back })];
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
    ["a struck paragraph the engine keeps between two tables, accepted", gone() + plain + gone() + plain + feeLine(), accept, { block: 4 }, { block: 3 }],
    ["the same, and a paragraph put in after it", gone() + plain + gone() + plain + feeLine() + marked("ins", ins("New")), accept, { block: 4 }, { block: 3 }],
    ["under two struck paragraphs with nothing left in them", gone() + gone() + feeLine(), accept, { block: 2 }, { block: 0 }],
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

  for (const [name, body, change, at, back] of [
    ["past a struck one left empty, accepted", marked("del", said("One ")) + gone() + para(said("Two")), accept, 2, 0],
    ["past one put in, rejected", marked("ins", said("One ")) + marked("ins", ins("New")) + para(said("Two")), reject, 2, 0],
    ["words put in, the mark struck, accepted", marked("del", ins("One ")) + para(said("Two")), accept, 1, 0],
    ["words struck, the mark put in, rejected", marked("ins", del("One ")) + para(said("Two")), reject, 1, 0],
  ])
    test(`joined to another's words, it is nowhere, and nowhere undone: ${name}`, () => assert.deepEqual(bothWays(body, change, at, back), [null, null]));

  // The engine takes no such paragraph out itself: it is gone in a file changed elsewhere, its changes with it.
  for (const [name, above, its, below] of [
    ["its mark struck", "", () => marked("del", said("Cap")), () => para(said("Cap "))],
    ["its mark put in", "", () => marked("ins", said("Cap")), () => para(said("Cap "))],
    ["its mark struck, the one below with changes of its own", "", () => marked("del", said("One ")), feeLine],
    ["its mark struck, under another struck one", gone(), () => marked("del", said("One ")), () => para(said("Two"))],
  ])
    test(`a paragraph with words showing deleted outright, ${name}: the box below goes with its own, and back`, () => {
      const [lead, one, two] = [above + para(said("Fee ")), its(), below()];
      const at = above ? 3 : 2;
      assert.deepEqual(bothWays(lead + one + two + para(said("After")), () => docxOf(`${lead}${two}${para(said("After"))}${section(11906, 16838)}`, Buffer.alloc(0), true), at, at - 1), [{ block: at - 1 }, { block: at }]);
    });

  test("words put in then struck above it, rejected: the box is never on the paragraph below its own", () => {
    const body = marked("ins", `<w:ins ${by()}>${del("x")}</w:ins>`) + para(said("Cap")) + marked("del", said("Words")) + para(said("After")) + para(said("End"));
    assert.deepEqual(bothWays(body, reject, 1, 0), [null, null]);
  });

  // One below comes to say what the box's does: that one is not its place, and its place cannot be told from it.
  for (const [name, above, its, below] of [
    ["both blank", "", "", ins("New")],
    ["both with the same words", marked("ins", ins("Fee")), said("Fee"), del("Fee")],
  ])
    test(`words put in then struck above it, rejected, and the one below left saying the same: never on that one, ${name}`, () => {
      const body = marked("ins", `<w:ins ${by()}>${del("x")}</w:ins>`) + above + para(its) + para(below) + para(said("After"));
      assert.deepEqual(bothWays(body, reject, above ? 2 : 1, 0), [null, null]);
    });

  // A paragraph that changed may have said anything, but it was never the table between the two that say the same.
  for (const [name, lead] of [["words put in", () => ins("New")], ["words put in then struck", () => `<w:ins ${by()}>${del("x")}</w:ins>`]])
    test(`two put in above it, rejected, a table and then its own words again below: it goes with its own paragraph, ${name}`, () => {
      const body = marked("ins", lead()) + marked("ins", `<w:ins ${by()}>${del("x")}</w:ins>`) + para(said("Fee")) + plain + para(said("Fee")) + para(said("After"));
      assert.deepEqual(bothWays(body, reject, 2, 0), [{ block: 0 }, { block: 2 }]);
    });

  // Two changes come as one: a paragraph deleted outright above the box, and the mark of the one below it settled.
  for (const [its, other] of [["del", "ins"], ["ins", "del"]])
    test(`one deleted outright above (${its}) and the mark below settled (${other}), in one step: never on the paragraph below its own`, () => {
      const [fee, own, after] = [para(said("Fee")), para(said("Cap ")), para(said("After"))];
      const body = fee + marked(its, said("Cap")) + own + marked(other, said("Payment is due")) + after;
      const left = docxOf(`${fee}${own}${para(said("Payment is due"))}${after}${section(11906, 16838)}`, Buffer.alloc(0), true);
      assert.deepEqual(bothWays(body, () => left, 2, 1), [null, null]);
    });

  test("an empty struck paragraph's box never goes to one put in after it, another struck one being kept between tables", () => {
    const body = plain + gone() + plain + marked("del", "") + marked("ins", ins("New")) + para(said("After"));
    assert.deepEqual(bothWays(body, accept, 3, 3), [null, null]);
  });

  test("nor where the one kept is a content control's last, which the blocks do not show", () => {
    const held = `<w:sdt><w:sdtContent>${marked("del", "")}</w:sdtContent></w:sdt>`;
    const body = para(said("A")) + held + plain + marked("del", "") + marked("ins", ins("New")) + para(said("After"));
    assert.deepEqual(bothWays(body, accept, 3, 3), [null, null]);
  });

  test("nothing come or gone, it is where it was, whatever its words say now", () => {
    assert.deepEqual(moved(feeLine(), reject, { block: 0 }), { block: 0 });
    assert.deepEqual(moved(plain, (b) => apply(b, { op: "docx_set_table_cell_text", block_index: 0, row: 0, col: 1, expect_text: "9,500", new_text: "1" }), cell(0, 0, 1)), cell(0, 0, 1));
  });
});
