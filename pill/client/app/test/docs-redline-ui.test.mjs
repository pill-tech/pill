// A Word file's tracked changes and margin comments reviewed in the app (`docx_track_changes_ui`): the review as it is
// worked out with no page (cards, places, colours, threads), what it stages run through the real engine (the prebuilt
// pill-office-wasm) on a contract in redline (`docs-redline-fixture.mjs`), and what is drawn only where the hub offers
// it. The same on a real page in Chrome: docs-redline-browser.test.mjs.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { commented, docxOf, drawing, footnote, link, para, section, symbol, words as said } from "./docx-fixture.mjs";
import { AT, DANIEL, MAYA, PLAIN, PRIYA, legalRedline, smallDocx } from "./docs-redline-fixture.mjs";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const J = JSON.stringify;
const [R, O, D] = await loadMany(["deliverables/office/redlineModel", "deliverables/office/officeOps", "deliverables/office/docModel"]);
const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
glue.initSync({ module: readFileSync(resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm")) });

const read = (name) => readFileSync(resolve(here, "../src", name), "utf8");
const code = (name) => read(name).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1");
const docOf = (bytes) => glue.inspect_document(bytes).document;
const apply = (bytes, ops) => glue.apply_operations(bytes, J(ops));
const ME = { author: "Sam Rivers", date: "2026-12-25T10:00:00Z" };
/** An edit as the app stages it: written by `redlineOps` for the document it is made on. */
const stage = (bytes, ops, who = ME) => apply(bytes, R.redlineOps(ops, docOf(bytes), who));
/** The words of block `k` retyped as `after`, as the paragraph's box does. */
const retype = (bytes, k, after, who) => stage(bytes, O.paragraphTextOps(k, docOf(bytes).blocks[k].text, after), who);
const cardsOf = (bytes) => R.changeCards(docOf(bytes).tracked_changes);
const by = (cards, author) => cards.filter((c) => c.author === author).map((c) => [c.group, c.text || c.label]);
const tracking = legalRedline({ track: true });
const base = legalRedline();

describe("the changes as cards", () => {
  test("each change a person made is one card, in the document's order, said in their words and never by an id", () => {
    const cards = cardsOf(base);
    assert.deepEqual(
      cards.map((c) => [c.group, c.author, c.text || c.label, c.part]),
      [
        ["delete", MAYA, "Provider", null],
        ["insert", MAYA, "Supplier", null],
        ["delete", DANIEL, "twelve (12)", null],
        ["insert", DANIEL, "twenty-four (24)", null],
        ["format", PRIYA, "Text formatting", null],
        ["delete", MAYA, "thirty (30)", null],
        ["insert", MAYA, "sixty (60)", null],
        ["move", DANIEL, "Notice by email is valid when sent.", null],
        ["insert", PRIYA, ", and interest at 4% a year on any sum paid late", null],
        ["delete", DANIEL, "USD 8,000", null],
        ["insert", DANIEL, "USD 9,500", null],
        ["insert", MAYA, ", in June", null],
        ["insert", MAYA, "Fees are fixed for the first year. After that the Supplier may raise them once a year by no more than 3%.", null],
        ["delete", DANIEL, "The Provider accepts no liability for work done by subcontractors.", null],
        ["format", PRIYA, "Paragraph formatting", null],
        ["move", DANIEL, "Notice by email is valid when sent.", null],
        ["delete", PRIYA, "2", "Header"],
        ["insert", PRIYA, "3", "Header"],
      ],
    );
    assert.equal(new Set(cards.map((c) => c.key)).size, cards.length, "a key each");
    assert.deepEqual(R.summaryTokens(cards, docOf(base).tracked_changes), ["8 ins", "6 del", "2 moved", "2 format", "3 authors"]);
    assert.deepEqual(R.authorsOf(cards).map((a) => a.name), [DANIEL, MAYA, PRIYA]);
  });

  test("a paragraph put in, or struck, goes with its own mark: one card settles both", () => {
    const cards = cardsOf(base);
    const added = cards.find((c) => c.at.block_index === AT.added);
    assert.equal(added.ids.length, 2);
    const cut = cards.find((c) => c.at.block_index === AT.cut);
    assert.equal(docOf(apply(base, R.settleCardOps(added, false))).blocks.length, docOf(base).blocks.length - 1, "rejected, the paragraph goes whole");
    assert.equal(docOf(apply(base, R.settleCardOps(cut, true))).blocks.length, docOf(base).blocks.length - 1, "accepted, the struck one does");
  });

  test("words typed with pauses between are one card; a key outlives the cards before it", () => {
    let b = tracking;
    for (const more of [" Signed", " in", " London."]) b = retype(b, AT.plain, docOf(b).blocks[AT.plain].text + more);
    const mine = cardsOf(b).filter((c) => c.author === ME.author);
    assert.deepEqual(mine.map((c) => c.text), [" Signed in London."]);
    const before = cardsOf(b);
    const after = cardsOf(apply(b, R.settleCardOps(before[0], true)));
    assert.ok(after.some((c) => c.key === mine[0].key), "the same card after another is accepted");
  });

  test("past what the engine lists, the summary says how many are shown of how many", () => {
    const changes = { insertions_count: 2000, deletions_count: 400, moves_count: 2, formatting_changes_count: 10, authors: ["A"], revisions: Array.from({ length: 2000 }, (_, k) => ({ id: String(k), kind: "insertion", author: "A", text: "x", location: { block_index: k, char_offset: 0 } })), revisions_truncated: true };
    assert.deepEqual(R.summaryTokens(R.changeCards(changes), changes), ["2,000 shown", "2,412 total"]);
  });

  test("a row, a cell, an unnamed author, a repeated id", () => {
    const at = { block_index: 1, row: 2 };
    const cards = R.changeCards({
      revisions: [
        { id: "7", kind: "insertion", author: "A", text: "", location: at },
        { id: "7", kind: "deletion", author: "B", text: "x", location: { block_index: 2, char_offset: 0 } },
        { id: "7", kind: "deletion", author: "B", text: "y", location: { block_index: 3, char_offset: 0 } },
        { id: "8", kind: "insertion", text: "z", location: { block_index: 4, char_offset: 0 } },
      ],
    });
    assert.deepEqual(cards.map((c) => [c.group, c.text || c.label, c.author]), [["table", "Row added", "A"], ["delete", "x", "B"], ["delete", "y", "B"], ["insert", "z", "Unknown"]]);
    assert.equal(new Set(cards.map((c) => c.key)).size, 4, "a repeated id is no key");
    assert.deepEqual(R.settleCardOps(cards[1], true), [{ op: "docx_accept_revisions", revision_ids: ["7"], author: "B" }], "its author tells it from the other's");
    assert.deepEqual(R.settleAllOps(cards, "Unknown", false), [{ op: "docx_reject_revisions", revision_ids: ["8"] }], "nobody's are settled by id");
  });
});

describe("accepting and rejecting", () => {
  test("one card, one author's, all of them (the header's too); a header's own card has no way to be settled alone", () => {
    const cards = cardsOf(base);
    const supplier = cards.find((c) => c.text === "Supplier");
    assert.match(docOf(apply(base, R.settleCardOps(supplier, false))).blocks[AT.parties].text, /\(the \) and/);
    const rest = cardsOf(apply(base, R.settleAllOps(cards, MAYA, true)));
    assert.deepEqual(R.authorsOf(rest).map((a) => a.name), [DANIEL, PRIYA]);
    assert.equal(cardsOf(apply(base, R.settleAllOps(cards, null, false))).length, 0);
    const header = cards.find((c) => c.part === "Header");
    assert.equal(R.settledAlone(header), false);
    assert.deepEqual(R.settleCardOps(header, true), []);
    assert.deepEqual(R.settleAllOps([], null, true), []);
  });

  test("next and previous go round, from none to the first or the last", () => {
    const cards = cardsOf(base);
    assert.equal(R.stepCard(cards, null, 1).key, cards[0].key);
    assert.equal(R.stepCard(cards, null, -1).key, cards.at(-1).key);
    assert.equal(R.stepCard(cards, cards.at(-1).key, 1).key, cards[0].key);
    assert.equal(R.stepCard([], null, 1), null);
  });
});

describe("typing while changes are tracked", () => {
  const text = (b, k = AT.plain) => docOf(b).blocks[k].text;
  const mine = (b) => by(cardsOf(b), ME.author);

  test("a word replaced is struck and put in, by the member, at the time; not tracking, it is only replaced", () => {
    const b = retype(tracking, AT.plain, PLAIN.replace("Each party", "Every party"));
    assert.equal(text(b), PLAIN.replace("Each party", "Every party"));
    assert.deepEqual(mine(b), [["delete", "ach"], ["insert", "very"]]);
    assert.ok(docOf(b).tracked_changes.revisions.filter((r) => r.author === ME.author).every((r) => r.date === ME.date));
    const plain = R.redlineOps(O.paragraphTextOps(AT.plain, PLAIN, "Changed."), docOf(base), ME);
    assert.ok(plain.every((op) => !("track_changes" in op) && !("author" in op)), "the engine refuses an author on a plain edit");
  });

  test("a slip in words just typed is put right in them: still one insertion, nothing struck", () => {
    let b = retype(tracking, AT.plain, `${PLAIN} Teh parties agree.`);
    b = retype(b, AT.plain, `${PLAIN} The parties agree.`);
    assert.deepEqual(mine(b), [["insert", " The parties agree."]]);
    b = retype(b, AT.plain, PLAIN);
    assert.deepEqual(mine(b), [], "taken out again, nothing is left of it");
    assert.equal(text(b), PLAIN);
  });

  test("a second pass over words already changed, across what was struck there", () => {
    let b = retype(tracking, AT.plain, PLAIN.replace("Each", "Every"));
    b = retype(b, AT.plain, PLAIN.replace("Each party", "All parties"));
    assert.equal(text(b), PLAIN.replace("Each party", "All parties"));
    const back = apply(b, [{ op: "docx_reject_revisions", author: ME.author }]);
    assert.equal(text(back), PLAIN, "and rejected, the words are as they were");
  });

  test("any run of edits reads as typed, and rejecting them gives the paragraph back", () => {
    const words = ["Each", "party", "signs", "both", "copies", "on", "the", "day", "agreed", "é", "😀"];
    let seed = 7;
    const rnd = (n) => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) % n;
    for (let round = 0; round < 25; round++) {
      let b = tracking;
      for (let k = 0; k < 8; k++) {
        const at = [...text(b)];
        const from = rnd(at.length + 1);
        const to = Math.min(at.length, from + rnd(14));
        const next = [...at.slice(0, from), rnd(4) ? words[rnd(words.length)] : "", ...at.slice(to)].join("");
        if (next === text(b)) continue;
        b = retype(b, AT.plain, next);
        assert.equal(text(b), next, `round ${round}, edit ${k}`);
      }
      assert.equal(text(apply(b, cardsOf(b).some((c) => c.author === ME.author) ? [{ op: "docx_reject_revisions", author: ME.author }] : [])), PLAIN, `round ${round}, rejected`);
    }
  });

  test("not tracking: a plain edit may cross words struck, and one inside words of yours stays in them", () => {
    let b = stage(base, O.paragraphTextOps(AT.notice, docOf(base).blocks[AT.notice].text, docOf(base).blocks[AT.notice].text.replace("on sixty (60)", "on sixty (60)").replace("end it on ", "end it by ")));
    assert.match(text(b, AT.notice), /end it by sixty/);
    assert.deepEqual(mine(b), []);
    b = apply(retype(tracking, AT.plain, `${PLAIN} Teh end.`), [{ op: "docx_set_track_revisions", enabled: false }]);
    b = retype(b, AT.plain, `${PLAIN} The end.`);
    assert.deepEqual(mine(b), [["insert", " The end."]]);
  });

  test("inside another person's insertion the engine refuses, and it is said as something to do", () => {
    const at = docOf(tracking).blocks[AT.parties].text;
    assert.throws(
      () => retype(tracking, AT.parties, at.replace("Supplier", "Provider")),
      (e) => {
        const words = `This part can't be edited here: it ${/unsupported: (.+)$/.exec(e.message ?? String(e))?.[1] ?? e.message}`;
        return R.refusedByChange(words);
      },
    );
    assert.equal(R.refusedByChange("This part can't be edited here: it anchors a comment."), false);
  });

  test("Enter: the new paragraph is yours, and deleting it before anyone accepts it leaves nothing", () => {
    const n = docOf(tracking).blocks.length;
    let b = stage(tracking, O.insertParagraphOps(AT.plain, "New clause."));
    assert.deepEqual(mine(b), [["insert", "New clause."]]);
    b = stage(b, O.deleteParagraphOps(AT.plain + 1, "New clause."));
    assert.deepEqual([docOf(b).blocks.length, mine(b)], [n, []]);
    b = stage(tracking, O.deleteParagraphOps(AT.plain, PLAIN));
    assert.deepEqual(mine(b), [["delete", PLAIN]], "one that was there before is struck");
  });

  test("a cell: only the words that changed are struck; what a cell holds already is typed round", () => {
    const cell = (b, r, c) => docOf(b).tables[0].cells[r][c];
    const set = (b, r, c, after) => stage(b, O.tableCellOps(AT.table, r, c, cell(b, r, c), after));
    let b = set(tracking, 2, 1, "USD 2,600");
    assert.equal(cell(b, 2, 1), "USD 2,600");
    assert.deepEqual(mine(b), [["delete", "4"], ["insert", "6"]]);
    assert.ok(docOf(b).tracked_changes.revisions.filter((r) => r.author === ME.author).every((r) => r.location.row === 2 && r.location.col === 1));
    b = set(tracking, 2, 2, "Yearly, in June or July");
    assert.deepEqual(mine(b), [["insert", " or July"]]);
    b = set(set(tracking, 2, 0, "Support dek"), 2, 0, "Support desk");
    assert.deepEqual(mine(b), [["insert", " desk"]]);
    assert.deepEqual(R.redlineOps(O.tableCellOps(AT.table, 2, 1, "USD 2,400", "x"), docOf(base), ME), O.tableCellOps(AT.table, 2, 1, "USD 2,400", "x"), "not tracking, a cell with no change is written as ever");
  });

  test("what is not words is staged as it is, and with nothing tracked or to track nothing is touched", () => {
    const format = O.runFormatOps(AT.plain, PLAIN, 0, 4, { bold: true });
    assert.deepEqual(R.redlineOps(format, docOf(tracking), ME), format);
    const clean = apply(base, [{ op: "docx_accept_revisions", all: true }]);
    const ops = O.paragraphTextOps(0, docOf(clean).blocks[0].text, "Agreement");
    assert.deepEqual(R.redlineOps(ops, docOf(clean), ME), ops);
    assert.deepEqual(R.redlineOps(ops, null, ME), ops);
  });
});

/** One step as `OfficeView` stages it: written, looked at where words of the member's own were withdrawn, kept or not. */
const step = async (bytes, ops, who = ME, cell = null) => {
  const doc = docOf(bytes);
  const plan = R.planRedline(ops, doc, who, cell);
  const now = apply(bytes, plan.ops);
  const looked = plan.rewrites.length + plan.withdrawn.length > 0;
  const kept = !looked || R.rewritesKept(plan, { doc, xml: await D.documentXml(bytes) }, { doc: docOf(now), xml: await D.documentXml(now) }, who.author);
  return { bytes: now, plan, looked, kept };
};
/** The table as the drawing engine draws it. */
const drawnOf = async (bytes) => {
  const { Engine } = await import("@p10node/office-engine/core");
  const drawn = [];
  const engine = new Engine((event, data) => event === "docx:blocks" && drawn.push(...data));
  try {
    await engine.open(bytes.slice().buffer, { name: "cells.docx" });
    await engine.call("docx.start");
  } finally {
    engine.dispose();
  }
  return drawn.find((b) => b.t === "tbl");
};
/** A file of one table of one row, its cells' paragraphs as given, with Track on. */
const trackedCells = (...inner) => {
  const cells = inner.map((x) => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>${x}</w:tc>`).join("");
  const plain = docxOf(`<w:tbl><w:tblPr/><w:tblGrid>${"<w:gridCol/>".repeat(inner.length)}</w:tblGrid><w:tr>${cells}</w:tr></w:tbl>${para(said("After"))}${section(11906, 16838)}`, Buffer.alloc(0), true);
  return apply(plain, [{ op: "docx_set_track_revisions", enabled: true }]);
};
/** A cell of the first row as its file has it: `*` a symbol, `|` a line's end, `/` a paragraph's, `{+put in}`, `{-struck}`. */
const cellXml = async (bytes, c) => {
  const cell = (await D.documentXml(bytes)).split("<w:tc>")[c + 1].split("</w:tc>")[0];
  return [...cell.matchAll(/<w:(?:t|delText)(?: [^>]*)?>([^<]*)<|<w:(sym|br|ins|del)\b[^>]*>|<\/w:(ins|del|p)>/g)]
    .map((m) => m[1] ?? { sym: "*", br: "|", ins: "{+", del: "{-" }[m[2]] ?? { ins: "}", del: "}", p: "/" }[m[3]])
    .join("")
    .slice(0, -1);
};
const retyped = (bytes, k, after) => {
  const { blocks, comments } = docOf(bytes);
  return step(bytes, O.paragraphTextOps(k, blocks[k].text, after, D.paragraphHeld(blocks[k], comments)));
};

describe("words of your own put right after they were saved", () => {
  const read1 = (b, k = AT.plain) => docOf(b).blocks[k].text;

  test("typed with pauses, a slip in any of them is put right in its own place: never refused, still one insertion", async () => {
    const words = ["hello", "letter", "all", "world", "committee", "off", "press", "boot", "see"];
    let seed = 11;
    const rnd = (n) => (seed = (seed * 1103515245 + 12345) & 0x7fffffff) % n;
    let fixed = 0;
    for (let round = 0; round < 40; round++) {
      const at = round % 2 ? PLAIN.length : PLAIN.indexOf("date");
      const whole = (put) => PLAIN.slice(0, at) + put + PLAIN.slice(at);
      let b = tracking;
      let put = "";
      for (let k = 0; k < 2 + (round % 4); k++) {
        put += `${k % 3 === 1 ? "" : " "}${words[rnd(words.length)]}`;
        b = (await retyped(b, AT.plain, whole(put))).bytes;
      }
      for (let k = 0; k < 3; k++) {
        const a = [...put];
        const x = 1 + rnd(a.length - 2);
        if (k === 0) [a[x], a[x + 1]] = [a[x + 1], a[x]];
        else if (k === 1) a.splice(x, 0, a[x]);
        else a.splice(x, 1);
        if (a.join("") === put) continue;
        put = a.join("");
        const r = await retyped(b, AT.plain, whole(put));
        assert.equal(r.kept, true, `round ${round}: ${put}`);
        b = r.bytes;
        fixed++;
        assert.equal(read1(b), whole(put), `round ${round}`);
        assert.deepEqual(by(cardsOf(b), ME.author), [["insert", put]], `round ${round}`);
      }
      assert.equal(read1(apply(b, [{ op: "docx_reject_revisions", author: ME.author }])), PLAIN);
    }
    assert.ok(fixed > 90, String(fixed));
  });

  test("a swap that leaves its letter beside the next pause's is not slid into it", async () => {
    let b = tracking;
    for (const more of [" wrold", "d", "s apart."]) b = (await retyped(b, AT.plain, read1(b) + more)).bytes;
    const r = await retyped(b, AT.plain, `${PLAIN} worldds apart.`);
    assert.equal(r.kept, true);
    assert.deepEqual(by(cardsOf(r.bytes), ME.author), [["insert", " worldds apart."]]);
  });

  test("in a cell of one line that holds a symbol, typed on after a pause: kept, the symbol too, and rejected it reads as it did", async () => {
    const tick = symbol("Wingdings", "F0FC");
    const file = await trackedCells(para(said("Yes ") + tick + said(" No")), para(tick), para(tick + said(" Done")));
    const cell = (b, c) => docOf(b).tables[0].cells[0][c];
    const symbols = async (b) => (await D.documentXml(b)).split("<w:sym ").length - 1;
    for (const [c, ...typed] of [
      [0, "Maybee", "Maybe"],
      [0, "Maybe", "Later"],
      [0, "Yes!  No", ""],
      [0, "Yes  No way", "Yes  No wya", "Yes  No way"],
      [1, "Pased", "Passed"],
      [2, " Done and dustd", " Done and dusted"],
    ]) {
      let b = file;
      const was = cell(b, c);
      for (const after of typed) {
        const { ops } = D.planCellEdit({ block: 0, row: 0, col: c }, await drawnOf(b), 3, cell(b, c), after, docOf(b).tracked_changes.track_revisions_enabled);
        const r = await step(b, ops);
        assert.equal(r.kept, true, `${J(typed)}: ${J(after)}`);
        b = r.bytes;
        assert.equal(cell(b, c), after, J(typed));
        assert.equal(await symbols(b), 3, `${J(typed)}: a symbol gone`);
      }
      const back = apply(b, [{ op: "docx_reject_revisions", author: ME.author }]);
      assert.deepEqual([cell(back, c), await symbols(back)], [was, 3], `${J(typed)}, rejected`);
    }
  });

  test("in a cell that holds a link, a picture, a note's mark or a comment, typed on after a pause: kept, and rejected it reads as it did", async () => {
    const cells = [
      para(said("See ") + link("our site") + said(" now")),
      para(link("our site")),
      para(said("Logo ") + drawing(1, "rId1", 95250, 95250) + said(" here")),
      para(said("Price") + footnote + said(" net")),
      para(said("Ask ") + commented(said("Ana")) + said(" soon")),
      para(said("Top ") + link("map")) + para(said("three") + footnote + said(" four")),
    ];
    const file = trackedCells(...cells);
    const cell = (b, c) => docOf(b).tables[0].cells[0][c];
    const all = async (b) => {
      const xml = await D.documentXml(b);
      return ["<w:hyperlink ", "<w:drawing>", "<w:footnoteReference ", "<w:commentReference "].map((x) => xml.split(x).length - 1);
    };
    /** The words of link `k` of the file, those struck left out. */
    const linked = async (b, k) => [...(await D.documentXml(b)).split("<w:hyperlink ")[k + 1].split("</w:hyperlink>")[0].matchAll(/<w:t(?: [^>]*)?>([^<]*)/g)].map((m) => m[1]).join("");
    for (const [c, typed, inLink] of [
      [0, ["See our page now", "See our pages now"], [0, "our pages"]],
      [0, ["See our sit now", "See our site now"], null],
      [0, ["See our new site now", "See our newer site now"], [0, "our newer site"]],
      [0, ["See the plan now", "See the plans now", "See the plan now"], [0, "the plan"]],
      [0, ["Maybee", "Maybe", "Later"], [0, ""]],
      [0, ["See draft our site now", "See draftour site now", "See draft our site now"], [0, "our site"]],
      [0, ["See our site, ok now", "See our siteok now"], [0, "our site"]],
      [0, ["Go to our site now", "Go too our site now"], [0, "our site"]],
      [0, ["See our site nwo", "See our site now and then"], [0, "our site"]],
      [1, ["the plna", "the plan"], [1, "the plan"]],
      [1, ["our site, or cal", "our site, or call"], [1, "our site"]],
      [1, ["", "Gone"], null],
      [2, ["Lgoo  here", "Logos  here"], null],
      [2, ["Gone", "Gone home"], null],
      [3, ["Prcies net", "Prices net"], null],
      [4, ["Ask Anna soon", "Ask Annna soon", "Ask Anna soon"], null],
    ]) {
      let b = file;
      const was = cell(b, c);
      for (const after of typed) {
        const tracking = docOf(b).tracked_changes.track_revisions_enabled;
        const { ops, inPlace } = D.planCellEdit({ block: 0, row: 0, col: c }, await drawnOf(b), cells.length, cell(b, c), after, tracking);
        const r = await step(b, ops, ME, inPlace);
        assert.equal(r.kept, true, `${J(typed)}: ${J(after)}`);
        b = r.bytes;
        assert.equal(cell(b, c), after, J(typed));
      }
      assert.deepEqual(await all(b), await all(file), `${J(typed)}: something gone`);
      if (inLink) assert.equal(await linked(b, inLink[0]), inLink[1], J(typed));
      const back = apply(b, [{ op: "docx_reject_revisions", author: ME.author }]);
      assert.deepEqual([cell(back, c), await all(back), await linked(back, 0)], [was, await all(file), "our site"], `${J(typed)}, rejected`);
    }
    // More than one line: written a stretch at a time.
    const lines = cell(file, 5);
    const { ops, inPlace } = D.planCellEdit({ block: 0, row: 0, col: 5 }, await drawnOf(file), cells.length, lines, "On top mapsthree four five", true);
    const r = await step(file, ops, ME, inPlace);
    assert.equal(r.kept, true);
    assert.deepEqual([cell(r.bytes, 5), await linked(r.bytes, 2), await all(r.bytes)], ["On top maps\nthree four five", "map", await all(file)], "a letter put after a link nobody else changed stands beside it");
  });

  test("words that start as the link after them does are put in and taken out beside it, in a paragraph and in a cell, tracked or not", async () => {
    const lines = [
      said("See ") + link("terms") + said(" now"),
      link("about us") + said(" now"),
      said("See the ") + link("terms") + said(" now"),
      said("all ") + link("about us") + said(" now"),
      said("terms ") + link("terms"),
    ];
    const cells = lines.map((x) => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>${para(x)}</w:tc>`).join("");
    const plain = docxOf(`${lines.map((x) => para(x)).join("")}<w:tbl><w:tblPr/><w:tblGrid>${"<w:gridCol/>".repeat(lines.length)}</w:tblGrid><w:tr>${cells}</w:tr></w:tbl>${para(said("After"))}${section(11906, 16838)}`, Buffer.alloc(0), true);
    const AT_TABLE = lines.length;
    /** Line `c` as the file has it: `[…]` a link, `{+put in}`, `{-struck}`. */
    const reads = async (b, c, inCell) => {
      const xml = await D.documentXml(b);
      const p = (inCell ? xml.split("<w:tbl>")[1] : xml).split("</w:p>")[c];
      const as = { hyperlink: "[", "/hyperlink": "]", ins: "{+", del: "{-", "/ins": "}", "/del": "}" };
      return [...p.matchAll(/<w:(?:t|delText)(?: [^>]*)?>([^<]*)<|<(\/?)w:(hyperlink|ins|del)\b[^>]*>/g)].map((m) => m[1] ?? as[m[2] + m[3]]).join("");
    };
    const textOf = (b, c, inCell) => (inCell ? docOf(b).tables[0].cells[0][c] : docOf(b).blocks[c].text);
    for (const tracked of [false, true])
      for (const inCell of [false, true]) {
        const file = tracked ? apply(plain, [{ op: "docx_set_track_revisions", enabled: true }]) : plain;
        for (const [c, typed, off, on] of [
          [0, ["See the terms now"], "See the [terms] now", "See {+the }[terms] now"],
          // The box saving itself at each letter.
          [0, ["See tterms now", "See thterms now", "See theterms now", "See the terms now"], "See the [terms] now", "See {+the }[terms] now"],
          [0, ["See the terms now", "See terms now"], "See [terms] now", "See [terms] now"],
          // The link's own words, and on: a longer word before it.
          [0, ["See termsheet terms now"], "See termsheet [terms] now", "See {+termsheet }[terms] now"],
          [0, ["See terrms now"], "See [terrms] now", "See [ter{+r}ms] now"],
          [1, ["all about us now"], "all [about us] now", "{+all }[about us] now"],
          [1, ["all about us now", "about us now"], "[about us] now", "[about us] now"],
          [2, ["See terms now"], "See [terms] now", "See {-the }[terms] now"],
          [3, ["about us now"], "[about us] now", "{-all }[about us] now"],
        ]) {
          const said = `${inCell ? "cell" : "paragraph"}, ${tracked ? "tracked" : "not tracked"}: ${J(typed)}`;
          let b = file;
          for (const after of typed) {
            let r;
            if (inCell) {
              const { ops, inPlace } = D.planCellEdit({ block: AT_TABLE, row: 0, col: c }, await drawnOf(b), lines.length, textOf(b, c, true), after, tracked);
              r = await step(b, ops, ME, inPlace);
            } else r = await retyped(b, c, after);
            assert.equal(r.kept, true, `${said}, ${J(after)}`);
            b = r.bytes;
            assert.equal(textOf(b, c, inCell), after, said);
          }
          const now = await reads(b, c, inCell);
          // Letters put in one at a time may be written as more than one insertion.
          assert.equal(now.replaceAll("}{+", ""), tracked ? on : off, said);
          if (tracked && now.includes("{")) assert.equal(await reads(apply(b, [{ op: "docx_reject_revisions", author: ME.author }]), c, inCell), await reads(file, c, inCell), `${said}, rejected`);
        }
      }

    // Enter pressed before the link takes what is after the caret, the link with it, whatever the words before it are.
    const doc = docOf(apply(plain, [{ op: "docx_set_track_revisions", enabled: true }]));
    const [cut] = R.planRedline(O.paragraphTextOps(4, "terms terms", "terms"), doc, ME).ops;
    assert.deepEqual([cut.start, cut.end, cut.expect_text], [5, 11, " terms"]);

    // The editor hands a paragraph's links on, and the words its comments are on.
    const editor = code("deliverables/office/DocumentEditor.tsx");
    assert.match(editor, /paragraphTextOps\(b\.block_index, b\.text, after, paragraphHeld\(b, liveDoc\(\)\?\.comments\)\)/);
    assert.match(editor, /paragraphTextOps\(now\.block_index, now\.text, words, paragraphHeld\(now, liveDoc\(\)\?\.comments\)\)/);
  });

  /** Line `c` as the file has it: `[…]` a link, `(…)` a comment, `{+put in}`, `{-struck}`. */
  const marksOf = async (bytes, c, inCell = false) => {
    const xml = await D.documentXml(bytes);
    const part = inCell ? xml.split("<w:tc>")[c + 1].split("</w:tc>")[0] : xml.split("</w:p>")[c];
    const as = { hyperlink: "[", "/hyperlink": "]", ins: "{+", del: "{-", "/ins": "}", "/del": "}", commentRangeStart: "(", commentRangeEnd: ")" };
    return [...part.matchAll(/<w:(?:t|delText)(?: [^>]*)?>([^<]*)<|<(\/?)w:(hyperlink|ins|del|commentRangeStart|commentRangeEnd)\b[^>]*>/g)].map((m) => m[1] ?? as[m[2] + m[3]]).join("");
  };

  test("words typed right before a comment, or a link taken out whole where it may be told from the letters beside it, as the paragraph and a cell have them", async () => {
    const lines = [said("Ask ") + commented(said("Ana")) + said(" soon"), said("看") + link("条款") + said("条")];
    const tc = (x) => `<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>${para(x)}</w:tc>`;
    for (const inCell of [false, true])
      for (const tracked of [false, true])
        for (const [c, typed, off, on] of [
          [0, ["Ask Al and Ana soon"], "Ask Al and (Ana) soon", "Ask {+Al and }(Ana) soon"],
          // The box saving itself as it is typed: one insertion still, and still before the comment.
          [0, ["Ask Al Ana soon", "Ask Al and Ana soon"], "Ask Al and (Ana) soon", "Ask {+Al and }(Ana) soon"],
          [0, ["Ask Anna soon"], "Ask (Anna) soon", "Ask (An{+n}a) soon"],
          [1, ["看条"], "看条", "看[{-条款}]条"],
        ]) {
          const how = `${inCell ? "cell" : "paragraph"}, ${tracked ? "tracked" : "not tracked"}: ${J(typed)}`;
          const plain = docxOf(`${inCell ? `<w:tbl><w:tblPr/><w:tblGrid><w:gridCol/><w:gridCol/></w:tblGrid><w:tr>${lines.map(tc).join("")}</w:tr></w:tbl>` : lines.map((x) => para(x)).join("")}${para(said("After"))}${section(11906, 16838)}`, Buffer.alloc(0), true);
          let b = tracked ? apply(plain, [{ op: "docx_set_track_revisions", enabled: true }]) : plain;
          for (const after of typed) {
            let r;
            if (inCell) {
              const doc = docOf(b);
              const { ops, inPlace } = D.planCellEdit({ block: 0, row: 0, col: c }, await drawnOf(b), lines.length, doc.tables[0].cells[0][c], after, tracked, null, doc.comments);
              r = await step(b, ops, ME, inPlace);
            } else r = await retyped(b, c, after);
            assert.equal(r.kept, true, `${how}, ${J(after)}`);
            b = r.bytes;
          }
          // An emptied link leaves its wrapper or not: no words are in it.
          assert.equal((await marksOf(b, c, inCell)).replace("[]", ""), tracked ? on : off, how);
        }
  });

  test("your own words typed on right before a comment, where they are of two looks: left as they are, the new ones beside them", () => {
    const look = (t, p, n) => `<w:ins w:id="${n}" w:author="${ME.author}" w:date="2026-12-01T00:00:00Z"><w:r><w:rPr>${p}</w:rPr><w:t xml:space="preserve">${t}</w:t></w:r></w:ins>`;
    const plain = docxOf(`${para(said("Ask ") + look("Al ", "<w:b/>", 91) + look("or", "<w:i/>", 92) + commented(said(" Ana")) + said(" soon"))}${section(11906, 16838)}`, Buffer.alloc(0), true);
    const doc = docOf(apply(plain, [{ op: "docx_set_track_revisions", enabled: true }]));
    const ops = O.paragraphTextOps(0, doc.blocks[0].text, "Ask Al or and Ana soon", D.paragraphHeld(doc.blocks[0], doc.comments));
    const plan = R.planRedline(ops, doc, ME);
    assert.equal(plan.mayPart, true);
    const apart = R.planRedline(ops, doc, ME, null, true);
    assert.deepEqual([apart.withdrawn, apart.rewrites, apart.mayPart], [[], [], false]);
  });

  /** A paragraph as its file has it, Track on or off. */
  const lineOf = (inner, tracked) => {
    const plain = docxOf(`${para(inner)}${para(said("After"))}${section(11906, 16838)}`, Buffer.alloc(0), true);
    return tracked ? apply(plain, [{ op: "docx_set_track_revisions", enabled: true }]) : plain;
  };
  let ownId = 91;
  const own = (t, look = "") => `<w:ins w:id="${ownId++}" w:author="${ME.author}" w:date="2026-12-01T00:00:00Z"><w:r><w:rPr>${look}</w:rPr><w:t xml:space="preserve">${t}</w:t></w:r></w:ins>`;

  test("one of two spaces before a comment, after words of yours of two looks: typed or taken out beside them, once writing them anew is not kept", async () => {
    const inner = said("Ask ") + own("Al ", "<w:b/>") + own("or ", "<w:i/>") + commented(said(" Ana")) + said(" soon");
    for (const [tracked, after, want] of [
      [true, "Ask Al or Ana soon", "Ask {+Al }{+or }({- }Ana) soon"],
      [true, "Ask Al or   Ana soon", "Ask {+Al }{+or }({+ } Ana) soon"],
      [false, "Ask Al or Ana soon", "Ask {+Al }{+or }(Ana) soon"],
    ]) {
      const how = `${tracked ? "tracked" : "not tracked"}: ${J(after)}`;
      const file = lineOf(inner, tracked);
      const first = await retyped(file, 0, after);
      assert.deepEqual([first.kept, first.plan.mayPart], [false, true], `${how}, yours written anew`);
      // As the view then stages it.
      const doc = docOf(file);
      const apart = R.planRedline(O.paragraphTextOps(0, doc.blocks[0].text, after, D.paragraphHeld(doc.blocks[0], doc.comments)), doc, ME, null, true);
      assert.deepEqual([apart.rewrites, apart.withdrawn, apart.mayPart], [[], [], false], how);
      const now = apply(file, apart.ops);
      assert.deepEqual([docOf(now).blocks[0].text, await marksOf(now, 0)], [after, want], how);
    }
  });

  test("words typed where your own end at a link's end and a comment starts are past both: yours, and the link, as they are", async () => {
    const yours = link("terms").replace(/<w:r>.*<\/w:r>/, (r) => `<w:ins w:id="91" w:author="${ME.author}" w:date="2026-12-01T00:00:00Z">${r}</w:ins>`);
    const r = await retyped(lineOf(said("See ") + yours + commented(said(" Ana")), true), 0, "See terms, Ana");
    assert.deepEqual([r.kept, r.plan.rewrites, r.plan.withdrawn, r.plan.mayPart], [true, [], [], false]);
    assert.equal(await marksOf(r.bytes, 0), "See [{+terms}]({+,} Ana)");
  });

  test("not tracked, a letter typed again at the start of your own words that start the paragraph, a comment on them: taken, among them", async () => {
    for (const [inner, after, want] of [
      [commented(own("Anna") + said(" soon")), "AAnna soon", "({+AAnna} soon)"],
      [commented(own("aab") + said("c")) + said(" x"), "aaabc x", "({+aaab}c) x"],
    ]) {
      const r = await retyped(lineOf(inner, false), 0, after);
      assert.deepEqual([r.kept, docOf(r.bytes).blocks[0].text, await marksOf(r.bytes, 0)], [true, after, want]);
    }
  });

  test("an edit that touches a link or a comment wherever it was made: all in one link, else a comment alone, else the first", () => {
    const at = (text, start, end, insert = "") => ({ start, end, expect: [...text].slice(start, end).join(""), insert });
    const text = [..."abcabcabc"];
    const places = [at("abcabcabc", 1, 4), at("abcabcabc", 2, 5), at("abcabcabc", 3, 6)];
    const link = { start: 3, end: 6 };
    assert.equal(O.placeBeside(text, [link], places), places[2], "the whole link, never part of it and a letter beside it");
    assert.equal(O.placeBeside(text, [{ start: 3, end: 4 }, { start: 5, end: 6, comment: true }], [places[0], at("abcabcabc", 4, 7)]).start, 4, "a comment before a link");
    assert.equal(O.placeBeside(text, [{ start: 2, end: 4 }], places.slice(0, 2)), places[0], "the first");
  });

  test("in a cell of more than one line that holds a symbol, your own words put right after a pause: kept, in their own line and on their own side", async () => {
    const tick = symbol("Wingdings", "F0FC");
    const br = "<w:r><w:br/></w:r>";
    const files = {
      break: trackedCells(para(said("Yes ") + tick + br + said("two"))),
      paragraphs: trackedCells(para(said("Yes ") + tick) + para(said("two"))),
      both: trackedCells(para(said("Yes ") + tick + said(" No") + br + said("two"))),
    };
    for (const [of, typed, want] of [
      ["break", ["Later", "Late"], "{-Yes }{+Late}*|{-two}"],
      ["break", ["Later", "Laters", "Later on"], "{-Yes }{+Later on}*|{-two}"],
      ["break", ["Yes twoLater", "Yes twoLate"], "Yes *|two{+Late}"],
      ["break", ["Yes, two", "Yes two"], "Yes *|two"],
      ["break", ["Yes twoLater", "Yes, twoLater", "Yes, twoLate"], "Yes{+,} *|two{+Late}"],
      ["paragraphs", ["Later", "Late"], "{-Yes }{+Late}*/{-two}"],
      ["paragraphs", ["Yes twoLater", "Yes twoLate", "Yes two"], "Yes */two"],
      ["paragraphs", ["Yes, two too", "Yes; two to"], "Yes{+;} */two{+ to}"],
      ["both", ["Yes  Nowtwo", "Yes  Notetwo"], "Yes * No{+te}|two"],
      ["both", ["Yes ,Maybetwo", "Yes ,Maybtwo"], "Yes *{- No}{+,Mayb}|two"],
    ]) {
      const file = files[of];
      const was = docOf(file).tables[0].cells[0][0];
      let b = file;
      for (const after of typed) {
        const before = docOf(b).tables[0].cells[0][0];
        const { ops, inPlace } = D.planCellEdit({ block: 0, row: 0, col: 0 }, await drawnOf(b), 1, before, after, true);
        const r = await step(b, ops, ME, inPlace);
        assert.equal(r.kept, true, `${of} ${J(typed)}: ${J(after)}`);
        b = r.bytes;
        assert.equal(docOf(b).tables[0].cells[0][0].replaceAll("\n", ""), after, J(typed));
      }
      assert.equal(await cellXml(b, 0), want, `${of} ${J(typed)}`);
      const back = want.includes("{") ? apply(b, [{ op: "docx_reject_revisions", author: ME.author }]) : b;
      assert.equal(docOf(back).tables[0].cells[0][0], was, `${J(typed)}, rejected`);
    }
  });

  test("a cell of one line that is not to be written whole, for a symbol somebody else put in, is written in place round it", async () => {
    const theirs = `<w:ins w:id="90" w:author="${MAYA}" w:date="2026-12-20T09:30:00Z">${symbol("Wingdings", "F0FC")}</w:ins>`;
    const file = trackedCells(para(said("Yes ") + theirs + said(" No")));
    const { ops, inPlace } = D.planCellEdit({ block: 0, row: 0, col: 0 }, await drawnOf(file), 1, "Yes  No", "Maybe", true);
    assert.equal(ops[0].op, "docx_set_table_cell_text");
    await assert.rejects(() => step(file, ops), "whole, the engine refuses it");
    const r = await step(file, O.cellSpanOps(inPlace), ME, inPlace);
    assert.equal(r.kept, true);
    assert.equal(await cellXml(r.bytes, 0), "{-Yes }{+Maybe}{+*}{- No}");
    // The view stages it so: the cell whole first, and in place only where that is refused.
    const view = code("deliverables/office/OfficeView.tsx");
    assert.match(view, /if \(!r\.ok && whole && cell\) \{\s*const spans = cellSpanOps\(cell\);\s*const again = planned\(spans, cell\);\s*const placed = await put\(again\?\.ops \?\? spans, again, spans\);\s*if \(placed\.ok\) r = placed;\s*\}/);
  });

  const run = (text, rpr = "") => `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;
  const ins = (id, inner, author = ME.author) => `<w:ins w:id="${id}" w:author="${author}" w:date="2026-12-20T09:30:00Z">${inner}</w:ins>`;
  const range = (id, inner) => `<w:commentRangeStart w:id="${id}"/>${inner}<w:commentRangeEnd w:id="${id}"/><w:r><w:commentReference w:id="${id}"/></w:r>`;
  const one = (inner, after, opts) => {
    const b = smallDocx([inner, run("Last.")], opts);
    return retyped(b, 0, after(docOf(b).blocks[0].text));
  };
  const fix = (t) => t.replace("wrold", "world");

  test("what holds more than plain words is never typed again over its own loss: it is kept, and said", async () => {
    for (const [what, inner, opts] of [
      ["bold in it", run("The ") + ins(1, run("new wrold ") + run("order", "<w:b/>")) + run(" holds.")],
      ["all of it bold, the words before it not", run("The ") + ins(1, run("wrold order", "<w:b/>")) + run(" holds.")],
      ["a footnote's mark", run("The ") + ins(1, `${run("new wrold")}<w:r><w:footnoteReference w:id="1"/></w:r>`) + run(" holds."), { footnote: true }],
      ["another's deletion in it", run("The ") + ins(1, `${run("new wrold")}<w:del w:id="2" w:author="${MAYA}" w:date="2026-12-21T09:30:00Z"><w:r><w:delText xml:space="preserve"> old</w:delText></w:r></w:del>${run(" order")}`) + run(" holds.")],
      ["a comment on some of it", run("The ") + ins(1, run("new wrold ")) + range(7, ins(2, run("order"))) + ins(3, run(" of")) + run(" holds."), { comments: [7] }],
      ["a comment's end in it", run("The ") + ins(1, `${run("new wrold ")}<w:commentRangeStart w:id="7"/>${run("order")}<w:commentRangeEnd w:id="7"/>`) + `<w:r><w:commentReference w:id="7"/></w:r>${run(" holds.")}`, { comments: [7] }],
      ["the same id on another clause of yours", run("The ") + ins(1, run("new wrold")) + run(" holds; and ") + ins(1, run("a second clause")) + run(".")],
      ["a formatting change in it", run("The ") + ins(1, run("new wrold", `<w:i/><w:rPrChange w:id="9" w:author="${MAYA}" w:date="2026-12-21T09:30:00Z"><w:rPr/></w:rPrChange>`)) + run(" holds.")],
      ["a bookmark in it", run("The ") + ins(1, `${run("new ")}<w:bookmarkStart w:id="4" w:name="b"/>${run("wrold")}<w:bookmarkEnd w:id="4"/>`) + run(" holds.")],
    ]) {
      const b = smallDocx([inner, run("Last.")], opts);
      const t = docOf(b).blocks[0].text;
      const after = what === "a comment on some of it" ? t.replace("wrold order", "world ordre") : fix(t);
      assert.notEqual(after, t, what);
      let r = null;
      try {
        r = await retyped(b, 0, after);
      } catch {
        continue; // Refused by the engine itself: nothing is written.
      }
      assert.deepEqual([r.looked, r.kept], [true, false], what);
    }
  });

  test("plain words beside a note, a link or a comment are put right, and stand on the same side of it", async () => {
    const note = '<w:r><w:footnoteReference w:id="1"/></w:r>';
    const b = smallDocx([run("The rule") + note + ins(1, run(" of the wrold")) + run(" holds."), run("Last.")], { footnote: true });
    const r = await retyped(b, 0, fix(docOf(b).blocks[0].text));
    if (r.kept) assert.ok((await D.documentXml(r.bytes)).indexOf("footnoteReference") < (await D.documentXml(r.bytes)).indexOf("world"), "never moved past it unsaid");
    const beside = await one(range(7, run("The rule")) + run(" of ") + ins(1, run("the wrold")) + run(" holds."), fix, { comments: [7] });
    assert.equal(beside.kept, true);
    assert.equal(docOf(beside.bytes).comments[0].anchor.quoted_text, "The rule");
    const over = await one(range(7, run("The rule of ") + ins(1, run("the wrold")) + run(" order")) + run(" holds."), fix, { comments: [7] });
    assert.equal(over.kept, true, "a comment round all of it");
    assert.equal(docOf(over.bytes).comments[0].anchor.quoted_text, "The rule of the world order");
    const parts = [run("The ") + ins(1, run("new wrold ")) + range(7, ins(2, run("order"))) + ins(3, run(" of")) + run(" holds."), { comments: [7] }];
    assert.equal((await one(parts[0], (t) => t.replace("order", "ordre"), parts[1])).kept, false, "a comment is never left on nothing by a word put right");
    assert.equal((await one(parts[0], (t) => t.replace("order", ""), parts[1])).kept, true, "but goes to nothing with its words");
  });

  test("a note between two of your insertions is never carried past words nobody edited", async () => {
    const note = '<w:r><w:footnoteReference w:id="1"/></w:r>';
    const b = smallDocx([run("Payable without ") + ins(1, run("set-off")) + note + run(", ") + ins(2, run("on the")) + run(" first of each month."), run("Last.")], { footnote: true });
    const text = docOf(b).blocks[0].text;
    const after = text.replace("set-off, on the", "setoff and at the");
    assert.notEqual(after, text);
    const r = await retyped(b, 0, after);
    assert.deepEqual([r.looked, r.kept], [true, false]);
    // One of them alone is still put right, the note where it was.
    const alone = await retyped(b, 0, text.replace("set-off", "setoff"));
    assert.equal(alone.kept, true);
    assert.match(await D.documentXml(alone.bytes), /setoff<\/w:t>(?:(?!<w:t[ >]).)*footnoteReference/);
  });

  test("a hyphen that never breaks is a word's own letter: put right with the rest, and kept", async () => {
    const r = await one(run("The ") + ins(1, `<w:r><w:t xml:space="preserve">wrold</w:t><w:noBreakHyphen/><w:t>wide</w:t></w:r>`) + run(" order."), fix);
    assert.equal(r.kept, true);
    assert.equal(docOf(r.bytes).blocks[0].text, "The world\u2011wide order.");
    assert.match(await D.documentXml(r.bytes), /world<\/w:t><w:noBreakHyphen\/>/);
  });

  test("in a bold sentence, bold words of yours stay bold", async () => {
    const r = await one(run("The ", "<w:b/>") + ins(1, run("wrold", "<w:b/>")) + run(" holds.", "<w:b/>"), fix);
    assert.equal(r.kept, true);
    assert.equal(docOf(r.bytes).blocks[0].text, "The world holds.");
    assert.match(await D.documentXml(r.bytes), /<w:b\/>(?:(?!<\/w:r>).)*world/);
  });

  test("a paragraph of yours is withdrawn whole only where it holds plain words; else it is struck", async () => {
    const mark = `<w:pPr><w:rPr><w:ins w:id="5" w:author="${ME.author}" w:date="2026-12-20T09:30:00Z"/></w:rPr></w:pPr>`;
    for (const [inner, kept, opts] of [
      [ins(1, run("New clause.")), true],
      [range(7, ins(1, run("New clause."))), false, { comments: [7] }],
      [ins(5, run("New clause.")), false],
    ]) {
      const b = smallDocx([run("First."), mark + inner, run("Last.")], opts);
      const r = await step(b, O.deleteParagraphOps(1, "New clause."));
      assert.deepEqual([r.looked, r.kept], [true, kept]);
      assert.equal(r.plan.struck[0].op, "docx_delete_paragraph");
      assert.equal(r.plan.struck[0].track_changes, true);
    }
  });

  test("another person's insertion is left to be settled first, and that is what is said", async () => {
    const plan = R.planRedline(O.paragraphTextOps(AT.parties, docOf(tracking).blocks[AT.parties].text, docOf(tracking).blocks[AT.parties].text.replace("Supplier", "Suplier")), docOf(tracking), ME);
    assert.equal(plan.blocked, true);
  });
});

describe("cards the file makes hard to tell apart", () => {
  const at = (block_index, char_offset, more = {}) => ({ block_index, char_offset, ...more });
  const cards = (revisions) => R.changeCards({ revisions });

  test("a paragraph's mark is folded into its words only where they are all of the paragraph", () => {
    const word = cards([
      { id: "1", kind: "paragraph_mark_deletion", author: "A", text: "", location: at(0, 20) },
      { id: "2", kind: "deletion", author: "A", text: "word", location: at(0, 4) },
    ]);
    assert.deepEqual(word.map((c) => [c.text || c.label, c.ids]), [["Paragraph break removed", ["1"]], ["word", ["2"]]]);
    const put = cards([
      { id: "1", kind: "paragraph_mark_insertion", author: "A", text: "", location: at(0, 20) },
      { id: "2", kind: "insertion", author: "A", text: "word", location: at(0, 16) },
    ]);
    assert.equal(put.length, 2);
    const whole = cards([
      { id: "1", kind: "paragraph_mark_insertion", author: "A", text: "", location: at(0, 8) },
      { id: "2", kind: "insertion", author: "A", text: "new ", location: at(0, 0) },
      { id: "3", kind: "insertion", author: "A", text: "word", location: at(0, 4) },
    ]);
    assert.deepEqual(whole.map((c) => [c.text, c.ids]), [["new word", ["1", "2", "3"]]]);
    const two = cards([
      { id: "1", kind: "paragraph_mark_deletion", author: "A", text: "", location: at(0, 0) },
      { id: "2", kind: "deletion", author: "B", text: "word", location: at(0, 0) },
    ]);
    assert.equal(two.length, 2, "another person's mark is their own");
  });

  test("rejecting one word never joins two paragraphs", () => {
    const b = smallDocx([
      `<w:pPr><w:rPr><w:ins w:id="1" w:author="${MAYA}" w:date="2026-12-20T09:30:00Z"/></w:rPr></w:pPr><w:r><w:t xml:space="preserve">First part </w:t></w:r><w:ins w:id="2" w:author="${MAYA}" w:date="2026-12-20T09:30:00Z"><w:r><w:t>here</w:t></w:r></w:ins>`,
      "<w:r><w:t>second part.</w:t></w:r>",
    ]);
    const word = cardsOf(b).find((c) => c.text === "here");
    assert.deepEqual(docOf(apply(b, R.settleCardOps(word, false))).blocks.map((x) => x.text), ["First part ", "second part."]);
    assert.equal(cardsOf(apply(b, R.settleCardOps(word, false))).length, 1, "its break is still there to settle");
  });

  test("a name with a space round it is shown clean and settled as it is written", () => {
    const b = smallDocx([`<w:r><w:t xml:space="preserve">One </w:t></w:r><w:ins w:id="1" w:author="Ann " w:date="2026-12-20T09:30:00Z"><w:r><w:t xml:space="preserve">two </w:t></w:r></w:ins><w:r><w:t xml:space="preserve">three </w:t></w:r><w:ins w:id="2" w:author="Ann" w:date="2026-12-20T09:30:00Z"><w:r><w:t>four</w:t></w:r></w:ins>`]);
    const all = cardsOf(b);
    assert.deepEqual(all.map((c) => c.author), ["Ann", "Ann"]);
    assert.deepEqual(R.authorsOf(all), [{ name: "Ann", count: 2 }]);
    assert.equal(docOf(apply(b, R.settleCardOps(all[0], false))).blocks[0].text, "One three four");
    assert.equal(docOf(apply(b, R.settleAllOps(all, "Ann", false))).blocks[0].text, "One three ");
    assert.equal(cardsOf(apply(b, R.settleAllOps(all, "Ann", true))).length, 0);
  });

  test("two changes under one id of one person's say they go together, and do; two people's do not", () => {
    const ins = (id, author, text) => `<w:ins w:id="${id}" w:author="${author}" w:date="2026-12-20T09:30:00Z"><w:r><w:t xml:space="preserve">${text}</w:t></w:r></w:ins><w:r><w:t xml:space="preserve"> and </w:t></w:r>`;
    const b = smallDocx([ins(7, MAYA, "one") + ins(7, MAYA, "two") + ins(7, DANIEL, "three") + ins(8, DANIEL, "four")]);
    const all = cardsOf(b);
    assert.deepEqual(all.map((c) => [c.text, c.linked]), [["one", 2], ["two", 2], ["three", 1], ["four", 1]]);
    assert.equal(new Set(all.map((c) => c.key)).size, 4);
    assert.deepEqual(cardsOf(apply(b, R.settleCardOps(all[1], false))).map((c) => c.text), ["three", "four"]);
    const bare = cards([
      { id: "7", kind: "insertion", text: "x", location: at(0, 0) },
      { id: "7", kind: "insertion", author: "B", text: "y", location: at(1, 0) },
      { id: "9", kind: "insertion", author: "B", text: "z", location: at(2, 0) },
      { id: "9", kind: "insertion", author: "C", text: "w", location: at(3, 0) },
    ]);
    assert.deepEqual(bare.map((c) => c.linked), [2, 2, 1, 1], "an id nobody's change has settles all of it");
    assert.deepEqual(R.settleCardOps(bare[1], true), [{ op: "docx_accept_revisions", revision_ids: ["7"] }]);
  });

  test("a card whose words were just put right is found again; one that is gone is not taken for its neighbour", async () => {
    let b = (await retyped(tracking, AT.plain, `${PLAIN} Teh parties agree.`)).bytes;
    const before = cardsOf(b);
    const was = before.find((c) => c.author === ME.author);
    b = (await retyped(b, AT.plain, `${PLAIN} The parties agree.`)).bytes;
    const now = R.cardAgain(cardsOf(b), was, before);
    assert.equal(now.text, " The parties agree.");
    assert.equal(cardsOf(apply(b, R.settleCardOps(now, true))).some((c) => c.author === ME.author), false);
    b = (await retyped(b, AT.plain, PLAIN)).bytes;
    assert.equal(R.cardAgain(cardsOf(b), was, before), null);
  });

  test("a card whose words were erased never settles the one beside it, which then stands where they did", async () => {
    const start = "The Supplier shall indemnify the Client for any loss.";
    const one = start.replace("the Client", "the Client and each of its affiliates worldwide");
    const two = one.replace("loss.", "loss for six years.");
    let b = smallDocx([`<w:r><w:t xml:space="preserve">${start}</w:t></w:r>`]);
    for (const text of [one, two]) b = (await retyped(b, 0, text)).bytes;
    const before = cardsOf(b);
    assert.deepEqual(before.map((c) => c.text.trim()), ["and each of its affiliates worldwide", "for six years"]);
    for (const [gone, left] of [[0, 1], [1, 0]]) {
      const erased = (await retyped(b, 0, two.replace(before[gone].text, ""))).bytes;
      const now = cardsOf(erased);
      assert.deepEqual(now.map((c) => c.text), [before[left].text]);
      assert.equal(R.cardAgain(now, before[gone], before), null, "nobody pressed the other");
      assert.equal(R.cardAgain(now, before[left], before).text, before[left].text, "which is still found as itself");
    }
    // Close enough to stand in the very place the words erased did.
    const near = smallDocx([`<w:r><w:t xml:space="preserve">Pay </w:t></w:r><w:ins w:id="1" w:author="${ME.author}" w:date="2026-12-20T09:30:00Z"><w:r><w:t xml:space="preserve">in full and promptly </w:t></w:r></w:ins><w:r><w:t xml:space="preserve">on </w:t></w:r><w:ins w:id="2" w:author="${ME.author}" w:date="2026-12-20T09:30:00Z"><w:r><w:t xml:space="preserve">demand </w:t></w:r></w:ins><w:r><w:t>only.</w:t></w:r>`]);
    const were = cardsOf(near);
    const erased = (await retyped(near, 0, "Pay on demand only.")).bytes;
    assert.equal(R.cardAgain(cardsOf(erased), were[0], were), null);
    assert.equal(docOf(erased).blocks[0].text, "Pay on demand only.");
    assert.deepEqual(cardsOf(erased).map((c) => c.text), ["demand "], "and is not settled");
  });

  test("an id let go of is given to the next change: a card is never taken for one that holds another's words", async () => {
    const ins = (id, text) => `<w:ins w:id="${id}" w:author="${ME.author}" w:date="2026-12-20T09:30:00Z"><w:r><w:t xml:space="preserve">${text}</w:t></w:r></w:ins>`;
    const run = (text) => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
    const near = smallDocx([run("Pay ") + ins(1, "in full and promptly ") + run("on ") + ins(2, "demnad ") + run("only.")]);
    const were = cardsOf(near);
    assert.equal(were.length, 2);
    const untracked = apply(near, [{ op: "docx_set_track_revisions", enabled: false }]);
    for (const [what, from, after] of [
      ["both rewritten as one", near, "Pay in full and on request only."],
      ["the first erased and the second put right in one go", near, "Pay on demand only."],
      ["Track off, the words between them deleted", untracked, "Pay in full and promptly demnad only."],
    ]) {
      const b = (await retyped(from, 0, after)).bytes;
      assert.equal(docOf(b).blocks[0].text, after, what);
      const now = cardsOf(b);
      for (const was of were) assert.equal(R.cardAgain(now, was, were), null, `${what}: ${was.text}`);
    }
    // One alone put right is still found, and the other as it stood.
    const right = cardsOf((await retyped(near, 0, "Pay in full and promptly on demand only.")).bytes);
    assert.deepEqual(were.map((was) => R.cardAgain(right, was, were)?.text), ["in full and promptly ", "demand "]);
    const more = cardsOf((await retyped(near, 0, "Pay in full and very promptly on demnad only.")).bytes);
    assert.deepEqual(were.map((was) => R.cardAgain(more, was, were)?.text), ["in full and very promptly ", "demnad "]);
  });

  test("an id two people's changes share: yours erased, the other's is not taken for it", async () => {
    const ins = (author, text) => `<w:ins w:id="7" w:author="${author}" w:date="2026-12-20T09:30:00Z"><w:r><w:t xml:space="preserve">${text}</w:t></w:r></w:ins>`;
    const b = smallDocx([`<w:r><w:t xml:space="preserve">Pay </w:t></w:r>${ins(ME.author, "now ")}<w:r><w:t xml:space="preserve">and </w:t></w:r>${ins(MAYA, "in full")}`]);
    const before = cardsOf(b);
    const now = cardsOf((await retyped(b, 0, "Pay and in full")).bytes);
    assert.deepEqual(now.map((c) => [c.author, c.key === before[0].key]), [[MAYA, true]], "her card has its key now");
    assert.equal(R.cardAgain(now, before[0], before), null);
  });
});

describe("what is said of a refusal", () => {
  test("in the words of what was done, with no number of the engine's", () => {
    const settling = { settling: true, blocked: false };
    const typing = { settling: false, blocked: false };
    assert.equal(R.refusalSaid("This part can't be edited here: it holds w:ins in that range; accept/reject it in Word.", settling), R.REDLINE_WORDS.settleInWord);
    assert.equal(R.refusalSaid("block 15 has no plain run at 73", typing), R.REDLINE_WORDS.cannotEdit);
    assert.equal(R.refusalSaid("block 15 has no plain run at 73", { settling: false, blocked: true }), R.REDLINE_WORDS.insideChange);
    assert.equal(R.refusalSaid("This part can't be edited here: it holds w:ins in that range.", typing), R.REDLINE_WORDS.insideChange);
    assert.equal(R.refusalSaid(R.REDLINE_WORDS.holdsMore, typing), R.REDLINE_WORDS.holdsMore);
    for (const said of Object.values(R.REDLINE_WORDS)) assert.doesNotMatch(said, /\d/);
  });
});

describe("who writes", () => {
  test("the member's name as Word takes it, else You; the time as their clock has it, to the second; initials", () => {
    const now = new Date(2026, 11, 25, 10, 11, 12, 345);
    assert.deepEqual(R.stampOf("  Sam\n Rivers ", now), { author: "Sam Rivers", date: "2026-12-25T10:11:12Z" });
    for (const none of [null, undefined, "", " \n"]) assert.equal(R.stampOf(none, now).author, "You");
    assert.equal([...R.stampOf("é".repeat(400), now).author].length, 255);
    assert.deepEqual(["Sam Rivers", "You", "Ana de la Cruz", "🙂", "李 雷"].map(R.initialsOf), ["SR", "Y", "AC", "", "李雷"]);
  });

  test("an edit made at two in the morning is that day's, east and west of UTC", () => {
    const was = process.env.TZ;
    try {
      for (const zone of ["Asia/Dubai", "America/Los_Angeles", "Pacific/Kiritimati", "UTC"]) {
        process.env.TZ = zone;
        for (const hour of [2, 23]) {
          const now = new Date(2026, 11, 25, hour, 0, 0);
          assert.equal(R.shortDate(R.stampOf("A", now).date, now), "Dec 25", `${zone}, ${hour}:00`);
        }
      }
    } finally {
      if (was === undefined) delete process.env.TZ;
      else process.env.TZ = was;
    }
  });

  test("a colour each while there are enough, the same whatever order they come in", () => {
    const names = [MAYA, DANIEL, PRIYA, "Sam Rivers"];
    const a = R.authorColours(names);
    assert.equal(new Set(a.values()).size, names.length);
    assert.deepEqual([...R.authorColours([...names].reverse())], [...a]);
    assert.equal(R.authorColours(Array.from({ length: 20 }, (_, k) => `p${k}`)).size, 20, "past six they are shared");
  });

  test("a day as it was written, its year only when it is another", () => {
    const now = new Date("2026-12-25T12:00:00Z");
    assert.deepEqual(["2026-12-14T23:59:00Z", "2024-02-03T00:00:00Z", "", null, "2026-19-01T00:00:00Z"].map((d) => R.shortDate(d, now)), ["Dec 14", "Feb 3, 2024", "", "", ""]);
  });
});

describe("comments", () => {
  test("threads in the document's order, replies with their root", () => {
    const threads = R.commentThreads(docOf(base).comments);
    assert.deepEqual(threads.map((t) => [t.root.author, t.replies.length, t.root.resolved]), [[DANIEL, 2, false], [PRIYA, 0, false], [MAYA, 0, false], [PRIYA, 0, true]]);
    const loop = R.commentThreads([{ id: "a", parent_id: "b", text: "" }, { id: "b", parent_id: "a", text: "" }, { id: "c", parent_id: "gone", text: "" }]);
    assert.ok(loop.some((t) => t.root.id === "c"), "one whose root is gone stands alone");
  });

  test("add on words, on a whole paragraph and in a cell; reply, resolve, reopen, delete: read back from the file", () => {
    const at = PLAIN.indexOf("this agreement");
    const place = R.commentPlace(AT.plain, docOf(base).blocks[AT.plain].para_id, null, PLAIN, at, at + 14);
    let b = apply(base, R.addCommentOps(place, PLAIN, "Which one?", ME));
    const made = docOf(b).comments.find((c) => c.author === ME.author);
    assert.deepEqual([made.anchor.quoted_text, made.text, made.initials, made.date], ["this agreement", "Which one?", "SR", ME.date]);
    b = apply(b, R.replyOps(made, "The new one.", ME));
    b = apply(b, [{ op: "docx_resolve_comment", comment_id: made.id, resolved: true }]);
    const t = R.commentThreads(docOf(b).comments).find((x) => x.root.id === made.id);
    assert.deepEqual([t.root.resolved, t.replies.map((r) => r.text)], [true, ["The new one."]]);
    assert.throws(() => apply(b, [{ op: "docx_delete_comment", comment_id: made.id }]), "a thread goes only whole");
    assert.equal(docOf(apply(b, [{ op: "docx_delete_comment", comment_id: made.id, cascade: true }])).comments.length, docOf(base).comments.length);
    assert.equal(R.commentPlace(AT.plain, null, null, PLAIN, 5, 5).quote, PLAIN, "a caret: all of the paragraph");
    assert.equal(R.commentPlace(0, null, null, "", 0, 0), null);
    const cell = R.commentPlace(AT.table, null, { row: 2, col: 0, para: 0 }, "Support", 0, 0);
    assert.deepEqual(docOf(apply(base, R.addCommentOps(cell, "Support", "Hours?", ME))).comments.at(-1).anchor.row, 2);
  });
});

describe("on the page", () => {
  const doc = docOf(base);
  const cards = R.changeCards(doc.tracked_changes);
  const threads = R.commentThreads(doc.comments);
  const colours = R.authorColours([MAYA, DANIEL, PRIYA]);
  const marks = R.redlineMarks(doc, cards, threads, colours);

  test("each mark is on its own words, and the pieces drawn always read as the paragraph", () => {
    for (const b of doc.blocks.filter((x) => x.kind === "paragraph")) {
      const m = marks.paragraphs.get(b.block_index);
      const pieces = R.redlinePieces([], b.text, m?.marks ?? []);
      assert.equal(pieces.map((p) => p.text).join(""), b.text, b.text);
    }
    const seen = (k) => R.redlinePieces([], doc.blocks[k].text, marks.paragraphs.get(k).marks).map((p) => (p.struck ? `[-${p.struck.text}-]` : `${p.added ? "[+" : ""}${p.text}${p.added ? "+]" : ""}${p.comments.length ? "*" : ""}`));
    assert.deepEqual(seen(AT.parties), ["This agreement is made between Northwind Studio LLC (the ", "[-Provider-]", "[+Supplier+]", ") and Harbour Labs Ltd (the Client)."]);
    assert.deepEqual(seen(AT.notice), ["Either party may end it on ", "[-thirty (30)-]", "[+sixty (60)+]*", " days' written notice*", ". ", "[-Notice by email is valid when sent.-]"]);
    assert.deepEqual(seen(AT.cut), ["[-The Provider accepts no liability for work done by subcontractors.-]"]);
  });

  test("runs and links keep their look inside a mark; offsets are the engine's code points", () => {
    const text = "a😀bc link";
    const runs = [{ text: "a😀b", css: "font-weight:700" }, { text: "c ", css: "" }, { text: "link", css: "", link: { safe: "https://example.com" } }];
    const out = R.redlinePieces(runs, text, [{ what: "ins", from: 3, to: 7, key: "k", colour: 0 }, { what: "del", from: 3, to: 3, key: "d", colour: 0, text: "x" }]);
    assert.deepEqual(out.map((p) => [p.struck ? "-" : p.text, p.css, !!p.added, !!p.link]), [["a😀", "font-weight:700", false, false], ["-", "font-weight:700", false, false], ["b", "font-weight:700", true, false], ["c ", "", true, false], ["l", "", true, true], ["ink", "", false, true]]);
    const m = R.redlineMarks({ blocks: [{ block_index: 0, kind: "paragraph", text }], tables: [] }, R.changeCards({ revisions: [{ id: "1", kind: "insertion", author: "A", text: "bc", location: { block_index: 0, char_offset: 2 } }] }), [], new Map());
    assert.deepEqual([m.paragraphs.get(0).marks[0].from, m.paragraphs.get(0).marks[0].to], [3, 5]);
  });

  test("words struck are set as the run beside them, in their own colour; alone in a paragraph, as the body is", () => {
    const at = (from) => [{ what: "del", from, to: from, key: "d", colour: 0, text: "x" }];
    const runs = [{ text: "ab", css: "font-size:11pt;color:#C0392B;font-family:Georgia,serif" }, { text: "cd", css: "font-size:9pt;text-decoration:underline" }];
    const face = (from) => R.redlinePieces(runs, "abcd", at(from), "font-size:12pt").find((p) => p.struck).css;
    assert.deepEqual([0, 1, 2, 4].map(face), ["font-size:11pt;font-family:Georgia,serif", "font-size:11pt;font-family:Georgia,serif", "font-size:9pt", "font-size:9pt"]);
    assert.equal(R.redlinePieces([], "", at(0), "font-size:12pt")[0].css, "font-size:12pt");
  });

  test("a cell's marks, a row's, a resolved comment only while it is looked at, and nothing guessed", () => {
    const t = marks.tables.get(AT.table);
    assert.deepEqual(t.cells.get("1:1").marks.map((m) => [m.what, m.from, m.to]), [["del", 0, 0], ["ins", 0, 9]]);
    assert.deepEqual(t.cells.get("2:2").marks.map((m) => [m.what, m.from, m.to]), [["ins", 6, 15]]);
    assert.equal(marks.paragraphs.get(AT.liability), undefined);
    const resolved = threads.find((x) => x.root.resolved).root.id;
    assert.equal(R.redlineMarks(doc, cards, threads, colours, undefined, resolved).paragraphs.get(AT.liability).marks.length, 1);
    const moved = R.redlineMarks({ blocks: [{ block_index: 0, kind: "paragraph", text: "other words" }], tables: [] }, R.changeCards({ revisions: [{ id: "1", kind: "insertion", author: "A", text: "bc", location: { block_index: 0, char_offset: 2 } }] }), [], new Map());
    assert.equal(moved.paragraphs.get(0).marks.length, 0, "words that are not there are not marked");
    assert.equal(R.cellParaAt(undefined, 0, 0, "a\nb", 1), null, "which line is a paragraph is not guessed");
    assert.deepEqual(marks.paragraphs.get(AT.law).wordless, true);
    assert.deepEqual([marks.paragraphs.get(AT.added).added, marks.paragraphs.get(AT.cut).struck], [true, true]);
  });

  test("a comment over several paragraphs is on each; one whose words are gone, on the word it stands at", () => {
    const blocks = ["one two", "three", "four five"].map((text, k) => ({ block_index: k, kind: "paragraph", text }));
    const of = (anchor) => R.redlineMarks({ blocks, tables: [] }, [], R.commentThreads([{ id: "1", text: "", anchor }]), new Map()).paragraphs;
    const over = of({ block_index: 0, start: 4, end: 4, end_block_index: 2, quoted_text: "two\nthree\nfour" });
    assert.deepEqual([0, 1, 2].map((k) => over.get(k).marks.map((m) => blocks[k].text.slice(m.from, m.to))), [["two"], ["three"], ["four"]]);
    assert.deepEqual(of({ block_index: 0, start: 5, end: 5, quoted_text: "" }).get(0).marks.map((m) => [m.from, m.to]), [[4, 7]]);
  });
});

describe("only where the hub offers it", () => {
  const features = ["tracked_changes", "comments", "charts"].map((feature) => ({ feature, level: feature === "charts" ? "preview_only" : "editable", count: 2, parts: [], targets: [] }));
  const map = { kind: "docx", level: "editable", operations: [], features };

  test("unsaid, both are still said to be kept as they are; said, neither is", () => {
    assert.deepEqual(O.disclosureItems(map).map((i) => i.label), ["Charts", "Comments", "Tracked changes"]);
    assert.deepEqual(O.disclosureItems(map, false), O.disclosureItems(map));
    assert.deepEqual(O.disclosureItems(map, true).map((i) => i.label), ["Charts"]);
  });

  test("asked in one place; every edit of a Word file goes through it, and nothing of the review is drawn without it", () => {
    const view = code("deliverables/office/OfficeView.tsx");
    assert.match(view, /const redline = createMemo\(\(\) => hasFeature\("docx_track_changes_ui"\) && inspection\(\)\?\.kind === "docx"\);/);
    assert.match(view, /disclosureItems\(inspection\(\)\?\.capabilities, redline\(\)\)/);
    assert.match(view, /const who = untrack\(redline\) \? stamp\(\) : null;[^;]*;\s*const planned = \(list: OfficePatch\[\], write\?: CellWrite \| null, apart\?: boolean\) => who && planRedline\(list, s\.view\.inspection\.document, who, write, apart\);\s*const plan = planned\(ops, cell\);/);
    assert.match(view, /s\.stage\(\{ label, ops: list \}, p && \(p\.rewrites\.length \|\| p\.withdrawn\.length\) \? kept\(p\) : undefined\);/);
    assert.match(view, /return again\?\.ok \? again : done;\s*\};\s*let r = await put\(plan\?\.ops \?\? ops, plan\);/, "parted from a comment where that may be, else as it was");
    assert.match(view, /if \(!r\.ok && plan\?\.withdrawn\.length && !plan\.rewrites\.length && [^\n]*s\.stage\(\{ label, ops: plan\.struck \}\);/);
    assert.equal((view.match(/s\.stage\(/g) ?? []).length, 2, "the one way in, and the same step struck instead");
    const editor = code("deliverables/office/DocumentEditor.tsx");
    assert.doesNotMatch(editor, /hasFeature/);
    assert.match(editor, /const redlineOn = createMemo\(\(\) => props\.api\.redline\?\.\(\) === true && !props\.compact\);/);
    assert.match(editor, /const reviewable = \(\) => redlineOn\(\) && ownFind\(\);/);
    assert.equal((editor.match(/<RedlineRail\b/g) ?? []).length, 1);
    assert.match(editor, /<Show when=\{reviewShown\(\)\}>\s*<div class="dlv-redline-dock"/);
    assert.match(editor, /const reviewShown = \(\) => reviewOpen\(\) && reviewable\(\) && !pagesOn\(\);/);
  });

  test("its tools stand once: at the menu bar's end where that is drawn, else first in the strip", () => {
    const editor = code("deliverables/office/DocumentEditor.tsx");
    assert.match(editor, /const reviewInBar = \(\) => reviewable\(\) && !phone\(\) && !coarse\(\) && surfaceW\(\) > MENUS_FOLD_MAX;/);
    assert.match(editor, /<Show when=\{reviewInBar\(\)\}>\{reviewBar\(\)\}<\/Show>/);
    assert.match(editor, /<Show when=\{!reviewInBar\(\)\}>\{reviewTools\(false\)\}<\/Show>/);
    // The same width the stylesheet folds the menu bar at, and the same it makes the review a sheet at.
    const fold = /MENUS_FOLD_MAX = (\d+)/.exec(editor)[1];
    assert.match(read("deliverables/office/docs-parity.css"), new RegExp(`@container \\(max-width: ${fold}px\\)\\{\\s*\\.dlv-docs-menubar\\{display:none\\}`));
    const sheet = /REVIEW_SHEET_MAX = (\d+)/.exec(editor)[1];
    assert.match(read("deliverables/office/css/redline.css"), new RegExp(`@container \\(max-width: ${sheet}px\\)\\{\\s*\\.dlv-redline\\{--_h`));
  });

  test("quiet words read at 4.5:1 on a card, on the card chosen, on its kind and on a comment's quoted words, Dark and Light", () => {
    const css = read("deliverables/office/css/redline.css");
    const kit = read("design/unified.css");
    const hex = (h) => [1, 3, 5].map((k) => Number.parseInt(h.slice(k, k + 2), 16));
    const tone = (name) => hex(new RegExp(`--u-${name}: (#[0-9a-f]{6})`).exec(kit)[1]);
    const lum = (rgb) => rgb.map((v) => v / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)).reduce((a, c, k) => a + c * [0.2126, 0.7152, 0.0722][k], 0);
    const mix = (a, b, part) => a.map((v, k) => v * part + b[k] * (1 - part));
    const part = (re) => Number(re.exec(css)[1]) / 100;
    const [soft, step, on, onStep, quote] = [/--_soft:color-mix\(in srgb,var\(--u-text\) (\d+)%/, /\.dlv-redline\{[^}]*?--u-step:color-mix\(in srgb,var\(--u-text\) (\d+)%/, /--_on:color-mix\(in srgb,var\(--rl-ink\) (\d+)%/, /--u-step:color-mix\(in srgb,var\(--u-text\) (\d+)%,var\(--_on\)\)/, /mark\{[^}]*var\(--rl-ink\) (\d+)%/].map(part);
    // The words, the quieter words and a card's own tone, as unified.css names them in each theme.
    for (const [selector, text, quiet, card] of [[".dlv-redline{--rl-0", tone("paper"), tone("ash"), tone("ink-3")], ['html[data-mode="paper"] .dlv-redline{--rl-0', tone("ink"), tone("graphite"), tone("paper")]]) {
      const rule = css.slice(css.indexOf(selector), css.indexOf("}", css.indexOf(selector)));
      const inks = [...rule.matchAll(/--rl-\d:(#[0-9A-F]{6})/g)].map(([, h]) => hex(h));
      assert.equal(inks.length, R.AUTHOR_COLOURS);
      const quieter = mix(text, quiet, soft);
      const pairs = [["on a card", quiet, card], ["its kind", quiet, mix(text, card, step)]];
      for (const ink of inks) {
        const chosen = mix(ink, card, on);
        pairs.push(["chosen", quieter, chosen], ["chosen, its kind", quieter, mix(text, chosen, onStep)], ["a quote", quieter, mix(ink, card, quote)], ["chosen, a quote", quieter, mix(ink, chosen, quote)]);
      }
      for (const [what, a, b] of pairs) {
        const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
        assert.ok((hi + 0.05) / (lo + 0.05) >= 4.5, `${selector} ${what}: ${((hi + 0.05) / (lo + 0.05)).toFixed(2)}`);
      }
    }
  });

  test("nothing of it is placed by left or right: it mirrors right to left", () => {
    const css = read("deliverables/office/css/redline.css").replace(/\/\*[\s\S]*?\*\//g, "");
    assert.doesNotMatch(css, /[{;](?:left|right|(?:margin|padding|border)-(?:left|right)|text-align:(?:left|right))\b/);
    assert.match(css, /\.dlv-rl-chips:is\(\[dir=rtl\],\[dir=rtl\] \*\)\{[^}]*to left/, "a fade says its side: it is turned");
  });

  test("an open cell's marks are held with its words while its box saves itself: what is unseen under it keeps its width", () => {
    const editor = code("deliverables/office/DocumentEditor.tsx");
    assert.match(editor, /const now = marks\(\)\?\.tables\.get\(b\.block_index\) \?\? null;\s*return \(shownRedline = heldBlock\(\) === b\.block_index \? shownRedline : now\);/);
    assert.equal((editor.match(/marks\(\)\?\.tables\.get\(/g) ?? []).length, 1, "read in one place");
  });

  test("with the review off a press is read as it always was", () => {
    assert.match(code("deliverables/office/DocumentEditor.tsx"), /pressOn = redlineOn\(\) && ev\.button === 0/);
  });

  test("words struck are never text of the page: no offset, copy, Find or note counts them", () => {
    const editor = code("deliverables/office/DocumentEditor.tsx");
    assert.match(editor, /if \(r\.struck\) return <del [^\n]*data-words=\{r\.struck\.parts \? undefined : r\.struck\.text\}>/);
    assert.match(read("deliverables/office/css/redline.css"), /\.dlv-rl-del::before\{content:attr\(data-words\);white-space:pre-wrap\}/);
  });

  test("flat and round: no line, no ring, no small corner on a control, and no shadow: a drawer and a sheet are a tone's step from the paper", () => {
    const css = read("deliverables/office/css/redline.css").replace(/\/\*[\s\S]*?\*\//g, "");
    assert.doesNotMatch(css, /inset 0 0 0|\bborder(?:-(?!radius)[\w-]+)?:(?!0)\d/);
    // A finger's thumb says its corner twice, across and down: half its face, past a clear edge thicker over it than beside it.
    const THUMB = "calc(22px - var(--_in))/22px";
    assert.equal(css.split(`border-radius:${THUMB}`).length, 2, "said once, for High Contrast and without it");
    for (const [, r] of css.matchAll(/border-radius:([^;}]+)/g)) if (r !== THUMB) assert.match(r, /--u-r-pill|--u-r-panel|--u-r-window|--u-r-hover|--_sheet-r/, r);
    for (const [, s] of css.matchAll(/box-shadow:([^;}]+)/g)) assert.equal(s, "none");
    for (const [, words] of Object.entries(R.REDLINE_WORDS)) assert.doesNotMatch(words, /w:|block|para_id|\bid\b/i);
  });

  test("every author's colour, and struck words, read at 4.5:1 on the white paper and the dimmed one", () => {
    const css = read("deliverables/office/css/redline.css");
    const lum = (rgb) => rgb.map((v) => v / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)).reduce((a, c, k) => a + c * [0.2126, 0.7152, 0.0722][k], 0);
    const hex = (h) => [1, 3, 5].map((k) => Number.parseInt(h.slice(k, k + 2), 16));
    const wash = (ink, part, dim) => [ink, [255, 255, 255]].map((c) => c.map((v) => v * dim)).reduce((a, c, k) => a.map((v, j) => v + c[j] * (k ? 1 - part : part)), [0, 0, 0]);
    for (const [selector, dim] of [[".dlv-office-doc{--rl-0", 1], [".dlv-office-doc[data-paper=dim]{--rl-0", 0.82]]) {
      const rule = css.slice(css.indexOf(selector), css.indexOf("}", css.indexOf(selector)));
      const part = Number(/--rl-wash:(\d+)%/.exec(rule)[1]) / 100;
      const inks = [...rule.matchAll(/--rl-(\d|struck):(#[0-9A-F]{6})/g)];
      assert.equal(inks.length, R.AUTHOR_COLOURS + 1);
      for (const [, name, h] of inks) {
        const ink = hex(h);
        for (const ground of [wash(ink, 0, dim), wash(ink, part, dim)]) {
          const [a, b] = [lum(ground), lum(ink.map((v) => v * dim))];
          assert.ok((a + 0.05) / (b + 0.05) >= 4.5, `${selector} ${name} ${h}: ${((a + 0.05) / (b + 0.05)).toFixed(2)}`);
        }
      }
    }
  });
});
