// Slides Iter 3 polish (the Slides 1E Review 2 residuals). With no page: an empty shape's held run styles kept by its
// slide and id (`pendingKeyOf`), dropped with a shape that is gone or has words (`prunePending`), its first words
// written over the look its empty paragraph already says (`heldLook`), an empty copy's run styles held, never staged
// (`clipOps`, `clipHeld`). On the real engine (the prebuilt `pill_office_wasm_bg.wasm`): why each of those holds. In
// the editor's source and CSS: the pending key everywhere, the prune, the carry on Duplicate and paste, Align text's
// unset state, the slide's own tools at the end of the bar, and the canvas's shape menu (Order, Duplicate, Delete).
// The in-app run and the 4-layer gate's pictures are `slides-iter2-1e.test.mjs`'s (one app, one deck).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { crc32, inflateRawSync } from "node:zlib";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const OFFICE = resolve(here, "../src/deliverables/office");
const WASM = resolve(OFFICE, "wasm/pill_office_wasm_bg.wasm");
const J = JSON.stringify;
const SRC = (f) => readFileSync(resolve(OFFICE, f), "utf8");

const [W, JR, S, O, D] = await loadMany(["deliverables/office/wasmClient", "deliverables/office/opJournal", "deliverables/office/editSession", "deliverables/office/officeOps", "deliverables/office/deckModel"]);

const B = (x, y, cx, cy) => ({ x, y, cx, cy });

// ------------------------------------------------------------------------------------------------- no page

describe("Iter 3: held run styles, by id", () => {
  test("P2-1: the key is the slide and the id (a reorder keeps it); the position only for a shape with no id", () => {
    assert.equal(D.pendingKeyOf(256, { shape_id: 7, shape_index: 3 }), "256:7");
    assert.equal(D.pendingKeyOf(256, { shape_id: 7, shape_index: 0 }), "256:7", "moved to the back: the same key");
    assert.equal(D.pendingKeyOf(256, { shape_id: null, shape_index: 3 }), "256:i3");
    assert.equal(D.pendingKeyOf(256, { shape_index: 3 }), "256:i3");
    assert.notEqual(D.pendingKeyOf(256, { shape_id: 7, shape_index: 3 }), D.pendingKeyOf(257, { shape_id: 7, shape_index: 3 }), "per slide");
  });

  test("P2-1: pruned with a shape that is gone or has words; kept while it is there and empty; the same object when nothing goes", () => {
    const slides = [
      { slide_id: 256, shapes: [{ shape_id: 2, shape_index: 0, has_text_frame: true, text: "Title" }, { shape_id: 7, shape_index: 1, has_text_frame: true, text: "" }] },
      { slide_id: 257, shapes: [{ shape_id: null, shape_index: 0, has_text_frame: true, text: "" }] },
    ];
    const held = { "256:7": { bold: true }, "257:i0": { font_family: "Arial" } };
    assert.equal(D.prunePending(held, slides), held, "all live: unchanged");
    const empty = {};
    assert.equal(D.prunePending(empty, slides), empty);
    // Deleted (or an Undo of its insert): gone; a later shape under the same id starts clean.
    const gone = D.prunePending({ ...held, "256:9": { italic: true } }, slides);
    assert.deepEqual(gone, held);
    // Typed into: its words carry the look now; nothing held for it any more.
    assert.deepEqual(D.prunePending({ "256:2": { bold: true }, "256:7": { bold: true } }, slides), { "256:7": { bold: true } });
    // Its slide deleted.
    assert.deepEqual(D.prunePending(held, [slides[0]]), { "256:7": { bold: true } });
    // A line (no text frame) never holds.
    assert.deepEqual(D.prunePending({ "258:4": { bold: true } }, [{ slide_id: 258, shapes: [{ shape_id: 4, shape_index: 0, has_text_frame: false, text: "" }] }]), {});
  });

  test("P2-2: the first words carry the empty paragraph's own look (endParaRPr) under what was held; nothing for a shape with words", () => {
    const styled = { has_text_frame: true, text: "", font_family: "Georgia", font_size_pt: 28, font_color: "1f2937", bold: true, fill: "3a6db8", alignment: "ctr" };
    assert.deepEqual(D.heldLook(styled), { font_family: "Georgia", size_pt: 28, color: "1F2937", bold: true }, "run-level only: fill and alignment are the shape's");
    assert.deepEqual(D.heldLook(styled, { font_family: "Arial", italic: true, fill: "000000" }), { font_family: "Arial", size_pt: 28, color: "1F2937", bold: true, italic: true }, "what was held here wins");
    assert.deepEqual(D.heldLook({ has_text_frame: true, text: "" }, { size_pt: 32 }), { size_pt: 32 });
    assert.equal(D.heldLook({ has_text_frame: true, text: "" }), undefined, "nothing said, nothing held");
    assert.equal(D.heldLook({ ...styled, text: "Hi" }, { bold: true }), undefined, "a shape with words writes its styles at once");
    assert.equal(D.heldLook({ has_text_frame: false, text: "" }, { bold: true }), undefined);
    assert.equal(D.heldLook(null, { bold: true }), undefined);
    // Written with the words as one step.
    const ops = D.textCommitOps(0, 256, { id: 7 }, "", "Hello", D.heldLook(styled));
    assert.equal(ops.length, 2);
    assert.deepEqual(ops[1].style, { text: { bold: true, color: "1F2937", size_pt: 28 }, font_family: "Georgia" });
  });

  test("m2: an empty copy's run styles are held for its first words, never staged on a box with no run; its fill still is", () => {
    const look = { bold: true, size_pt: 32, font_family: "Arial", fill: "3A6DB8", alignment: "center" };
    const empty = { text: "", bounds: B(0, 0, 100, 100), look, rtl: false, name: null, nonce: "n" };
    const ops = D.clipOps(0, 256, 5, empty, B(10, 10, 100, 100));
    assert.equal(ops[0].op, "pptx_add_text_box");
    assert.deepEqual(ops[1], { op: "pptx_set_shape_style", slide_index: 0, slide_id: 256, shape: { index: 5 }, style: { fill: "3A6DB8", alignment: "center" } });
    assert.deepEqual(D.clipHeld(empty), { bold: true, size_pt: 32, font_family: "Arial" });
    assert.equal(D.clipOps(0, 256, 5, { ...empty, look: { bold: true } }, B(10, 10, 100, 100)).length, 1, "only run styles: no style op at all");
    // A copy with words writes its whole look at once, as before.
    const words = { ...empty, text: "Hi" };
    assert.deepEqual(D.clipOps(0, 256, 5, words, B(10, 10, 100, 100))[1].style, { fill: "3A6DB8", text: { bold: true, size_pt: 32 }, font_family: "Arial", alignment: "center" });
    assert.equal(D.clipHeld(words), null);
    assert.equal(D.clipHeld({ text: "", look: { fill: "000000" } }), null, "nothing run-level");
  });
});

// ------------------------------------------------------------------------------------------------- the real engine

function memoryStorage() {
  const m = new Map();
  return { getItem: (k) => m.get(k) ?? null, setItem: (k, v) => m.set(k, v), removeItem: (k) => m.delete(k) };
}
const KEY = { deliverableId: "del_it3", baseRevisionId: "rev_1", baseSha256: "ef".repeat(32) };

async function engine() {
  const glue = await import(pathToFileURL(resolve(OFFICE, "wasm/pill_office_wasm.js")).href);
  glue.initSync({ module: readFileSync(WASM) });
  const refusalOf = (e) => (typeof e === "object" && e && "code" in e ? new W.OfficeRefusal(e) : e);
  return {
    glue,
    engine: {
      async inspectDocument(bytes) {
        try {
          return glue.inspect_document(bytes);
        } catch (e) {
          throw refusalOf(e);
        }
      },
      async applyOperationsDetailed(bytes, batch) {
        try {
          return glue.apply_operations_detailed(bytes, J(batch));
        } catch (e) {
          throw refusalOf(e);
        }
      },
    },
  };
}

/** A part of a package, as text (the central directory's entries, stored or deflated). */
function partText(bytes, name) {
  const b = Buffer.from(bytes);
  let end = b.length - 22;
  while (end >= 0 && b.readUInt32LE(end) !== 0x06054b50) end--;
  for (let k = 0, at = b.readUInt32LE(end + 16); k < b.readUInt16LE(end + 10); k++) {
    const nameLen = b.readUInt16LE(at + 28);
    const local = b.readUInt32LE(at + 42);
    const n = b.subarray(at + 46, at + 46 + nameLen).toString("utf8");
    if (n === name) {
      const from = local + 30 + b.readUInt16LE(local + 26) + b.readUInt16LE(local + 28);
      const raw = b.subarray(from, from + b.readUInt32LE(at + 20));
      return (b.readUInt16LE(at + 10) === 8 ? inflateRawSync(raw) : Buffer.from(raw)).toString("utf8");
    }
    at += 46 + nameLen + b.readUInt16LE(at + 30) + b.readUInt16LE(at + 32);
  }
  return null;
}
const shapeXml = (xml, id) => {
  const sp = xml.slice(xml.search(new RegExp(`cNvPr id="${id}"`)));
  return sp.slice(0, sp.indexOf("</p:sp>"));
};

/** Every part of a package, in its order: name and bytes. */
function parts(bytes) {
  const b = Buffer.from(bytes);
  let end = b.length - 22;
  while (end >= 0 && b.readUInt32LE(end) !== 0x06054b50) end--;
  const out = [];
  for (let k = 0, at = b.readUInt32LE(end + 16); k < b.readUInt16LE(end + 10); k++) {
    const nameLen = b.readUInt16LE(at + 28);
    const local = b.readUInt32LE(at + 42);
    const name = b.subarray(at + 46, at + 46 + nameLen).toString("utf8");
    const from = local + 30 + b.readUInt16LE(local + 26) + b.readUInt16LE(local + 28);
    const raw = b.subarray(from, from + b.readUInt32LE(at + 20));
    out.push({ name, data: b.readUInt16LE(at + 10) === 8 ? inflateRawSync(raw) : Buffer.from(raw) });
    at += 46 + nameLen + b.readUInt16LE(at + 30) + b.readUInt16LE(at + 32);
  }
  return out;
}
/** A package of these parts, stored (as a PowerPoint save of the same parts would read). */
function zipStored(entries) {
  const locals = [];
  const centrals = [];
  let offset = 0;
  for (const { name, data } of entries) {
    const n = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0);
    lh.writeUInt16LE(20, 4);
    lh.writeUInt16LE(0x21, 12);
    lh.writeUInt32LE(crc, 14);
    lh.writeUInt32LE(data.length, 18);
    lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(n.length, 26);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0);
    ch.writeUInt16LE(20, 4);
    ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0x21, 14);
    ch.writeUInt32LE(crc, 16);
    ch.writeUInt32LE(data.length, 20);
    ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(n.length, 28);
    ch.writeUInt32LE(offset, 42);
    locals.push(lh, n, data);
    centrals.push(ch, n);
    offset += 30 + n.length + data.length;
  }
  const cd = Buffer.concat(centrals);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8);
  eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, cd, eocd]);
}
/** A styled empty paragraph, as PowerPoint or an agent leaves an emptied placeholder: Georgia, 28 pt, bold. */
const STYLED_END = '<a:endParaRPr lang="en-US" sz="2800" b="1" dirty="0"><a:latin typeface="Georgia"/></a:endParaRPr>';
function withStyledEnd(xml, id) {
  const at = xml.search(new RegExp(`cNvPr id="${id}"`));
  const stop = xml.indexOf("</p:sp>", at);
  let sp = xml.slice(at, stop);
  if (/<a:endParaRPr[^>]*\/>/.test(sp)) sp = sp.replace(/<a:endParaRPr[^>]*\/>/, STYLED_END);
  else if (/<a:endParaRPr[\s\S]*?<\/a:endParaRPr>/.test(sp)) sp = sp.replace(/<a:endParaRPr[\s\S]*?<\/a:endParaRPr>/, STYLED_END);
  else if (sp.includes("<a:p/>")) sp = sp.replace("<a:p/>", `<a:p>${STYLED_END}</a:p>`);
  else sp = sp.replace("</a:p>", `${STYLED_END}</a:p>`);
  return xml.slice(0, at) + sp + xml.slice(stop);
}

const engineSkip = existsSync(WASM) ? false : "no prebuilt pill-office-wasm in the tree";

describe("Iter 3 on the real engine (prebuilt pill-office-wasm)", { skip: engineSkip }, () => {
  const open = async (name) => {
    const { glue, engine: e } = await engine();
    const bytes = Buffer.from(glue.create_blank("pptx"));
    const { session } = await S.OfficeEditSession.open(bytes, e, new JR.OpJournal({ ...KEY, deliverableId: name }, memoryStorage()));
    return { e, session, slide: () => session.view.inspection.deck.slides[0], size: () => D.slideSize(session.view.inspection.deck) };
  };

  test("P2-1: an Undo of an insert and a fresh insert: the held look of the first never reaches the second", async (t) => {
    const s = await open("reinsert");
    const sid = s.slide().slide_id;
    let r = await s.session.stage({ label: "Insert shape", ops: O.addShapeOps(0, sid, "rect", D.shapeInsertBox("rect", s.size())) });
    assert.equal(r.ok, true, r.message);
    const first = s.slide().shapes.find((x) => x.preset === "rect");
    let pending = { [D.pendingKeyOf(sid, first)]: { bold: true, font_family: "Arial" } };
    assert.deepEqual(D.prunePending(pending, s.session.view.inspection.deck.slides), pending, "held while it is there and empty");
    await s.session.undo();
    pending = D.prunePending(pending, s.session.view.inspection.deck.slides);
    assert.deepEqual(pending, {}, "undone away: dropped");
    r = await s.session.stage({ label: "Insert shape", ops: O.addShapeOps(0, sid, "rect", D.shapeInsertBox("rect", s.size())) });
    const second = s.slide().shapes.find((x) => x.preset === "rect");
    t.diagnostic(`first id ${first.shape_id}, second id ${second.shape_id}`);
    assert.deepEqual(D.heldLook(second, pending[D.pendingKeyOf(sid, second)]), D.heldLook(second), "the new shape starts clean, whatever id it took");
  });

  test("P2-1: a reorder moves the position, never the key; the engine's Duplicate copies none of an empty shape's held look", async () => {
    const s = await open("reorder");
    const sid = s.slide().slide_id;
    await s.session.stage({ label: "Insert shape", ops: O.addShapeOps(0, sid, "rect", D.shapeInsertBox("rect", s.size())) });
    const rect = s.slide().shapes.find((x) => x.preset === "rect");
    const key = D.pendingKeyOf(sid, rect);
    const r = await s.session.stage({ label: "Send to back", ops: O.reorderShapeOps(0, sid, { id: rect.shape_id }, "back") });
    assert.equal(r.ok, true, r.message);
    const moved = s.slide().shapes.find((x) => x.shape_id === rect.shape_id);
    assert.equal(moved.shape_index, 0);
    assert.notEqual(D.shapeKeyOf(sid, moved), D.shapeKeyOf(sid, rect), "the look's key moved with its position");
    assert.equal(D.pendingKeyOf(sid, moved), key, "the held look's did not");
    // Duplicate: the copy is the source's bytes, and an empty shape's held styles are not in them (the editor carries them).
    const bytes0 = Buffer.from(s.session.view.bytes);
    const direct = await s.e.applyOperationsDetailed(bytes0, { ops: O.shapeStyleOps(0, sid, O.shapeById(moved.shape_id, moved.shape_index), { font_family: "Arial", text: { bold: true } }) });
    assert.deepEqual(Buffer.from(direct.bytes), bytes0, "held styles: no byte of the source");
    const before = s.slide();
    await s.session.stage({ label: "Duplicate shape", ops: O.duplicateShapeOps(0, sid, O.shapeById(moved.shape_id, moved.shape_index)) });
    const copy = s.slide().shapes.find((x) => !before.shapes.some((y) => y.shape_id === x.shape_id));
    assert.ok(copy, "the copy");
    assert.equal(D.holdsRunStyle(copy), true, "empty too: it holds what the editor carries over");
    assert.notEqual(D.pendingKeyOf(sid, copy), key);
  });

  test("P2-2: an empty paragraph that says its look (endParaRPr): read back, and the first words are written in it, one step", async () => {
    const { glue, engine: e } = await engine();
    // An empty text box, then its empty paragraph styled in the XML (PowerPoint's emptied, styled placeholder).
    let bytes = Buffer.from(glue.create_blank("pptx"));
    const sid0 = glue.inspect_document(bytes).deck.slides[0].slide_id;
    const addBox = (text) => Buffer.from(glue.apply_operations(bytes, J([{ op: "pptx_add_text_box", slide_index: 0, slide_id: sid0, x: 914_400, y: 914_400, cx: 3_000_000, cy: 600_000, text }])));
    try {
      bytes = addBox("");
    } catch {
      // A box that takes no empty text: one with words, then emptied.
      bytes = addBox("Seed");
      const seed = glue.inspect_document(bytes).deck.slides[0].shapes.find((x) => x.text === "Seed");
      bytes = Buffer.from(glue.apply_operations(bytes, J(D.textCommitOps(0, sid0, O.shapeById(seed.shape_id, seed.shape_index), "Seed", ""))));
    }
    const deck0 = glue.inspect_document(bytes).deck;
    const box0 = deck0.slides[0].shapes.find((x) => x.has_text_frame && x.text === "" && !x.placeholder);
    assert.ok(box0, "the empty text box");
    const part = deck0.slides[0].part_path ?? "ppt/slides/slide1.xml";
    const styled = zipStored(parts(bytes).map((p) => (p.name === part ? { name: p.name, data: Buffer.from(withStyledEnd(p.data.toString("utf8"), box0.shape_id), "utf8") } : p)));
    assert.match(shapeXml(partText(styled, part), box0.shape_id), /typeface="Georgia"/, "the styled empty paragraph is in the package");
    const { session } = await S.OfficeEditSession.open(styled, e, new JR.OpJournal({ ...KEY, deliverableId: "endpara" }, memoryStorage()));
    const slide = () => session.view.inspection.deck.slides[0];
    const empty = slide().shapes.find((x) => x.shape_id === box0.shape_id);
    assert.equal(D.holdsRunStyle(empty), true);
    const read = D.seedLook(empty);
    assert.deepEqual({ font_family: read.font_family, size_pt: read.size_pt, bold: read.bold }, { font_family: "Georgia", size_pt: 28, bold: true }, "the engine reads the empty paragraph's look back");
    // Without the fold (the 1E commit): the words alone lose it.
    const sel = O.shapeById(empty.shape_id, empty.shape_index);
    const plain = await e.applyOperationsDetailed(Buffer.from(session.view.bytes), { ops: D.textCommitOps(0, slide().slide_id, sel, "", "Hello") });
    const lost = shapeXml(partText(plain.bytes, part), box0.shape_id);
    const lostRun = lost.slice(lost.indexOf("<a:r>"), lost.indexOf("<a:t>Hello"));
    console.log(`# words alone: run ${JSON.stringify(lostRun.slice(0, 200))}`);
    // With it: held over the read back (Arial held here wins over Georgia; 28 pt and bold kept).
    const held = D.heldLook(empty, { font_family: "Arial" });
    assert.deepEqual(held, { font_family: "Arial", size_pt: 28, bold: true });
    const staged = session.state.staged;
    const r = await session.stage({ label: "Edit text", ops: D.textCommitOps(0, slide().slide_id, sel, "", "Hello", held) });
    assert.equal(r.ok, true, r.message);
    assert.equal(session.state.staged, staged + 1, "the words and their look: one step");
    const tx = shapeXml(partText(session.view.bytes, part), box0.shape_id);
    const rPr = tx.slice(tx.indexOf("<a:r>"), tx.indexOf("<a:t>Hello"));
    assert.match(rPr, /typeface="Arial"/);
    assert.match(rPr, /\bb="1"/);
    assert.match(rPr, /\bsz="2800"/);
    const after = D.seedLook(slide().shapes.find((x) => x.shape_id === box0.shape_id));
    assert.deepEqual({ font_family: after.font_family, size_pt: after.size_pt, bold: after.bold }, { font_family: "Arial", size_pt: 28, bold: true }, "read back from the words");
    // With nothing held here, the empty paragraph's own look alone goes in with the words.
    await session.undo();
    const back = slide().shapes.find((x) => x.shape_id === box0.shape_id);
    assert.equal(back.text, "", "undone in one");
    await session.stage({ label: "Edit text", ops: D.textCommitOps(0, slide().slide_id, sel, "", "Hello", D.heldLook(back)) });
    const own = D.seedLook(slide().shapes.find((x) => x.shape_id === box0.shape_id));
    assert.deepEqual({ font_family: own.font_family, size_pt: own.size_pt, bold: own.bold }, { font_family: "Georgia", size_pt: 28, bold: true });
  });

  test("m2: a run style on an empty pasted box changes no byte (why it is held); its fill does", async () => {
    const s = await open("paste");
    const sid = s.slide().slide_id;
    const next = D.nextShapeIndex(s.slide());
    const clip = { text: "", bounds: B(914_400, 914_400, 3_000_000, 600_000), look: { fill: "3A6DB8", bold: true, font_family: "Arial" }, rtl: false, name: null, nonce: "n" };
    const r = await s.session.stage({ label: "Paste", ops: D.clipOps(0, sid, next, clip, clip.bounds) });
    assert.equal(r.ok, true, r.message);
    const pasted = s.slide().shapes.find((x) => x.shape_index === next);
    assert.ok(pasted && D.holdsRunStyle(pasted), "an empty text box");
    assert.equal(pasted.fill?.toUpperCase(), "3A6DB8", "the fill went in");
    const bytes0 = Buffer.from(s.session.view.bytes);
    const direct = await s.e.applyOperationsDetailed(bytes0, { ops: O.shapeStyleOps(0, sid, O.shapeById(pasted.shape_id, pasted.shape_index), D.lookStyle(D.clipHeld(clip))) });
    assert.deepEqual(Buffer.from(direct.bytes), bytes0, "the run styles would have been an ignored op");
  });
});

// ------------------------------------------------------------------------------------------------- the source

describe("Iter 3: the editor's source and CSS", () => {
  const src = SRC("PresentationEditor.tsx");
  const css = SRC("slides-parity.css");

  test("P2-1: every read and write of the held styles goes by the pending key; pruned on every deck change; carried by Duplicate and paste", () => {
    assert.match(src, /\.\.\.\(holdsRunStyle\(shape\) \? pending\(\)\[pendingKeyOf\(s\.slide_id, shape\)\] : undefined\)/);
    assert.doesNotMatch(src, /pending\(\)\[key\]|untrack\(pending\)\[key\]|dropPending\(key\)/, "never by the look's own key (it has the position in it)");
    assert.match(src, /const deckSlides = createMemo\(\(\) => viewNow\(\)\.inspection\.deck\?\.slides \?\? \[\]\);\s*createEffect\(\s*deckSlides,\s*\(all\) => \{\s*setPending\(\(m\) => prunePending\(m, all\)\);\s*\},/);
    // ⌘D: the copy holds the source's held styles.
    assert.match(src, /const held = holdsRunStyle\(shape\) \? untrack\(pending\)\[pendingKeyOf\(slideId, shape\)\] : undefined;/);
    assert.equal(src.split("if (held && holdsRunStyle(added)) setPending((m) => ({ ...m, [pendingKeyOf(slideId, added)]: { ...held } }));").length - 1, 2, "Duplicate and paste");
  });

  test("P2-2 and m2: the first words go in with `heldLook`; a pasted empty shape keeps only its paragraph look as set", () => {
    assert.match(src, /const held = heldLook\(shape, untrack\(pending\)\[pkey\]\);/);
    assert.match(src, /const held = clipHeld\(clip\);\s*const given = held \? paragraphLook\(clip\.look\) : clip\.look;/);
  });

  test("m1: Align text says no alignment when none is known (its own name, an unset glyph), never Left", () => {
    assert.match(src, /aria-label=\{alignNow\(\) \? `Align text, \$\{alignNow\(\)!\.tool\}` : "Align text"\}/);
    assert.match(src, /data-unset=\{alignNow\(\) \? undefined : "true"\}/);
    assert.match(src, /<Show when=\{alignNow\(\)\} fallback=\{<Ic i="i-align-unset" class="ic dlv-sp-talign-unset" \/>\}>/);
    assert.doesNotMatch(src, /\?\? TEXT_ALIGNMENTS\[0\]/, "no fallback to Left");
    assert.match(css, /\.dlv-tool\.dlv-sp-talign\[data-unset=true\]>\.dlv-sp-talign-unset\{/);
    // m4: one JSDoc above the radios.
    assert.equal(src.split("/** Align text's choices").length - 1, 1);
  });

  test("m4: the slide's own tools at the end of the bar's changing part (after Background, before Speaker notes), never before Zoom", () => {
    const bar = src.slice(src.indexOf('<div class="dlv-office-tools dlv-sp-toolbar"'), src.indexOf("Background › Custom color"));
    const at = (needle) => {
      const i = bar.indexOf(needle);
      assert.ok(i >= 0, needle);
      return i;
    };
    const zoom = at('<MenuTrigger class="dlv-tool dlv-sp-zoom"');
    const slideTools = at('<ToolGroup label="Slide">');
    assert.ok(at("{menusButton()}") < zoom);
    assert.ok(zoom < at('<ToolGroup label="Tools">'));
    assert.ok(at('aria-label="Background"') < slideTools, "after Background");
    assert.ok(at('<Show when={toolShape()}>') < slideTools, "after a picked shape's tools (never both drawn)");
    assert.ok(slideTools < at('label="Speaker notes"'), "before Speaker notes");
    assert.match(bar, /<Show when=\{editable\(\) && !toolShape\(\)\}>\s*<ToolSep \/>\s*<ToolGroup label="Slide">/);
    assert.match(css, /\.dlv-sp-font\{display:inline-flex;flex:none;align-items:center;gap:2px\}/);
  });

  test("2B.5: the canvas's shape menu: one menu, each shape its context area, the shape picked as it opens; Order, Duplicate, Delete", () => {
    assert.match(src, /<Menu controller=\{shapeMenu\} onAction=\{run\} onPayloadChange=\{\(p: unknown\) => typeof p === "string" && pickForMenu\(p\)\} onOpenChange=/);
    assert.match(src, /<MenuContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-shape-ctx" collisionPadding=\{8\} aria-label="Shape">/);
    assert.match(src, /<MenuContextTrigger class="dlv-sp-ctx" payload=\{h\(\)\.key\} disabled=\{!editable\(\)\}>\s*<button/);
    assert.match(src, /onContextMenu=\{\(\) => pickForMenu\(h\(\)\.key\)\}/);
    // Step 4 P2-A: however the menu opens (a finger's hold sends no contextmenu), the press under it ends: no drag armed.
    assert.match(src, /onOpenChange=\{\(o: boolean\) => o && onShapeMenuOpen\(\)\}>/);
    // Round 2 P2-A2: a press while the menu is open (a hold would take it over, no onOpenChange) closes it, nothing more.
    assert.match(src, /<Menu controller=\{shapeMenu\} onAction=\{run\}/);
    assert.match(src, /if \(shapeMenu\.isOpen\(\)\) \{\s*shapeMenu\.close\(\);\s*swallowClick = true;\s*downWasPicked = false;\s*return;\s*\}/);
    assert.match(src, /const onShapeMenuOpen = \(\) => \{\s*if \(pressing\) \{\s*swallowClick = true;\s*downWasPicked = false;\s*\}\s*onContextMenu\(\);\s*\};/);
    const menu = src.slice(src.indexOf("dlv-sp-shape-ctx"), src.indexOf("<For each={canvas()}"));
    const order = menu.indexOf("Order");
    const dup = menu.indexOf('mi("dup-shape", "Duplicate"');
    const del = menu.indexOf('mi("del-shape", "Delete"');
    assert.ok(order >= 0 && dup > order && del > dup, "Order, Duplicate, Delete");
    assert.match(menu, /\{orderItems\(\)\}/);
    // The context area wraps its shape without a box of its own: the shape stays placed on the slide.
    assert.match(css, /\.dlv-sp-ctx\{display:contents\}/);
  });
});
