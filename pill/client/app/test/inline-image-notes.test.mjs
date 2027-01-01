// Notes on a picture inside a document (an ask's page, its brief, a notice, a Markdown deliverable): the picture opens
// in the Deliverable Overlay taking notes where the document's notes go, and where a note is on the picture (its name,
// and a pin, a box or all of it) is said as tokens everywhere it is shown, and to the agent. A read-only surface with no
// notes offers no Notes at all.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const src = (p) => readFileSync(resolve(SRC, p), "utf8");

globalThis.__pg = { notes: [], added: [], dismissed: [], changed: 0 };
const STUBS = {
  "../attach/batch": "const notesFor = () => [], addNote = () => 'dn0', changeNote = () => {}, dropNote = () => {};",
  "../asks/pageCache": "const notesOf = (page) => globalThis.__pg.notes.filter((n) => n.page === page);",
  "../asks/pageNotes": `
    const shownOf = (notes) => notes.map((n, i) => { const a = JSON.parse(n.anchor); return { id: n.id, n: i + 1, anchor: a, text: n.body, kind: n.kind, version: n.version, state: n.state, how: "", ...(a.title ? { title: a.title } : {}) }; });
    let __id = 0;
    const addPageNote = async (page, version, anchor, text) => {
      if (text === "refuse") return "This deliverable has too many open notes. Dismiss some first.";
      globalThis.__pg.notes.push({ id: "nte_" + ++__id, page, version, kind: "draw", anchor: JSON.stringify(anchor), body: text, state: "open" });
      globalThis.__pg.added.push({ page, version, anchor, text });
      return null;
    };
    const dismissPageNote = async (page, note) => { const n = globalThis.__pg.notes.find((x) => x.id === note); if (n) n.state = "dismissed"; globalThis.__pg.dismissed.push(note); return null; };
  `,
};
const [B, T, F, L] = await loadMany(["deliverables/noteSinkBridge", "deliverables/types", "attach/format", "deliverables/imageNoteLabel"], STUBS);
const R = await load("md/imageRef");
const N = await load("asks/pageNotes", {
  "../sync": "const send = () => ({ answer: Promise.resolve({ ok: true }) });",
  "./pageCache": 'const isPendingNote = () => false, optimisticAddNote = () => "pending-note-1", optimisticDismissNote = () => {}, reconcilePageNote = () => {}, rollbackPageNote = () => {};',
});

const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const ME = { kind: "member", member: "mem_1" };
const BOX = { kind: "geometry", x: 0.35, y: 0.61, w: 0.29, h: 0.06 };
const PIN = { kind: "geometry", x: 0.42, y: 0.68, w: 0, h: 0 };

// ------------------------------------------------------------------ the words

test("a region of a picture reads as tokens: Pin (x, y), Box (x, y · w×h), Whole image; named by its picture first", () => {
  assert.equal(T.describeSelector(PIN), "Pin (42%, 68%)");
  assert.equal(T.describeSelector(BOX), "Box (35%, 61% · 29%×6%)");
  assert.equal(T.describeSelector({ kind: "geometry", x: 0, y: 0, w: 1, h: 1 }), "Whole image");
  assert.equal(T.describeSelector({ ...BOX, label: "Q3 chart" }), "Q3 chart · Box (35%, 61% · 29%×6%)");
  assert.equal(T.describeSelector({ ...PIN, label: "Q3 chart" }), "Q3 chart · Pin (42%, 68%)");
  assert.equal(T.describeSelector({ kind: "geometry", x: 0, y: 0, w: 1, h: 1, label: "Q3 chart" }), "Q3 chart · Whole image");
  // A long name is cut at 32 characters; the place on it never is.
  const long = T.describeSelector({ ...BOX, label: "Expanded Interrupted run on Desktop — Dark" });
  assert.equal(long, "Expanded Interrupted run on Des… · Box (35%, 61% · 29%×6%)");
  assert.equal(T.describeSelector({ ...BOX, label: "   " }), "Box (35%, 61% · 29%×6%)", "a blank name is none");
  for (const s of [PIN, BOX]) assert.doesNotMatch(T.describeSelector(s), /^Region$|\.\s|\bat\b/, "never a bare Region, never a sentence");
});

test("the same place on two pictures of one document is two places", () => {
  const a = T.selectorKey({ ...BOX, label: "Desktop — Dark" });
  const b = T.selectorKey({ ...BOX, label: "Desktop — Light" });
  assert.notEqual(a, b);
  assert.equal(a, T.selectorKey({ ...BOX, label: "Desktop — Dark" }));
  assert.equal(T.selectorKey(BOX), "geometry::0.35,0.61,0.29,0.06");
});

test("a note's chip names its picture and the shape on it, as tokens; an unnamed picture is its shape alone", () => {
  const box = { shape: "box", x: 0.35, y: 0.61, w: 0.29, h: 0.06 };
  const att = (shape) => ({ on: "image", name: `pill-att://${ATT}`, ...(shape ? { shape } : {}) });
  assert.equal(F.shapeToken(box), "Box (35%, 61% · 29%×6%)");
  assert.equal(F.shapeToken({ shape: "pin", x: 0.42, y: 0.68 }), "Pin (42%, 68%)");
  assert.equal(F.shapeToken({ shape: "box", x: 0, y: 0, w: 1, h: 1 }), "Whole image");
  assert.equal(F.shapeToken({ shape: "circle", cx: 0.5, cy: 0.5, r: 0.25 }), "Circle (50%, 50% · r 25%)");
  assert.equal(F.shapeToken({ shape: "path", points: [[0, 0], [1, 1]] }), "Drawing (2 points)");
  assert.equal(F.notePlace(att(box), "Q3 chart"), "Q3 chart · Box (35%, 61% · 29%×6%)");
  assert.equal(F.notePlace(att({ shape: "box", x: 0, y: 0, w: 1, h: 1 }), "Q3 chart"), "Q3 chart · Whole image", "the whole picture keeps its name");
  assert.equal(F.notePlace(att({ shape: "pin", x: 0.42, y: 0.68 }), "Q3 chart"), "Q3 chart · Pin (42%, 68%)");
  assert.equal(F.notePlace(att({ shape: "box", x: 0, y: 0, w: 1, h: 1 })), "Whole image", "no name: never an id, never 'Picture'");
  assert.equal(F.notePlace(att({ shape: "pin", x: 0.42, y: 0.68 })), "Pin (42%, 68%)");
  assert.equal(F.notePlace({ on: "image", name: "out/chart.png", shape: box }), "out/chart.png · Box (35%, 61% · 29%×6%)");
  assert.equal(F.notePlace({ on: "pdf", name: "q3.pdf", page: 2, shape: box }, "Q3 report"), "Q3 report, page 2 · Box (35%, 61% · 29%×6%)");
  // No shape: as `placeOf` says it.
  assert.equal(F.notePlace(att(), "Q3 chart"), "Q3 chart");
  assert.equal(F.notePlace({ on: "diff", path: "a.rs", line: 3 }), "a.rs:3");
  for (const w of [F.notePlace(att(box)), F.notePlace(att(box), "Q3 chart")]) assert.doesNotMatch(w, /att_[0-9A-Z]{26}/);
});

test("the AskNoteChips, the draft's chips and the sent message's chips read the place with notePlace", () => {
  const chips = src("asks/AskNotes.tsx");
  assert.match(chips, /const where = \(\) => notePlaceParts\(n\.anchor, n\.title\);/);
  assert.match(chips, /<span class="anks num">\{where\(\)\.name \? ` · \$\{where\(\)\.token\}` : where\(\)\.token\}<\/span>/, "the place on the picture in a part of its own, ` · ` balanced");
  const css = src("design/asks-pages.css");
  assert.match(css, /\.anks\{flex:none;white-space:pre\}/, "never cut, its spaces kept");
  // A phone: two rows, so the place and the note's own words both read (Hive P1-1).
  for (const at of [/@media \(max-width:600px\)\{\s*\.ankc\{display:grid;grid-template-columns:auto minmax\(0,1fr\) auto;grid-template-areas:"n w x" ". t \.";/, /\.phn \.ankc\{display:grid;grid-template-columns:auto minmax\(0,1fr\) auto;grid-template-areas:"n w x" ". t \.";/]) assert.match(css, at);
  assert.match(css, /\.phn \.ankc>\.anx\{grid-area:t;max-width:none\}/);
  assert.deepEqual(F.notePlaceParts({ on: "image", name: `pill-att://${ATT}`, shape: { shape: "pin", x: 0.42, y: 0.68 } }, "Q3 chart"), { name: "Q3 chart", token: "Pin (42%, 68%)" });
  assert.deepEqual(F.notePlaceParts({ on: "image", name: `pill-att://${ATT}`, shape: { shape: "pin", x: 0.42, y: 0.68 } }), { name: "", token: "Pin (42%, 68%)" });
  assert.doesNotMatch(chips, /The whole picture/, "the chip never drops the picture's name for 'The whole picture'");
  // The draft's chip reads its place once (`where`), for its words and both buttons' names.
  const draftChips = src("attach/Chips.tsx");
  assert.match(draftChips, /const where = \(\) => notePlace\(props\.note\.anchor, props\.note\.title\);/);
  // Shown by the file's own name and its line (the folders before it gone), whole in its tooltip.
  assert.match(draftChips, /<span class="acw" title=\{where\(\)\}>\s*\{where\(\)\.replace\(\/\^\.\*\\\/\/, ""\)\}\s*<\/span>/);
  assert.doesNotMatch(draftChips, /placeOf\(/);
  assert.match(src("attach/Sent.tsx"), /<code>\{notePlace\(n\.anchor\)\}<\/code>/);
});

test("the answer's words keep their coordinates, as sentences an agent reads", async () => {
  const A = await load("asks/askNotes");
  const n = { id: "x", anchor: { on: "image", name: `pill-att://${ATT}`, shape: { shape: "box", x: 0.35, y: 0.61, w: 0.29, h: 0.06 } }, title: "Expanded Interrupted run on Desktop — Dark", text: "Too tight" };
  assert.equal(A.whereWords(n), "Expanded Interrupted run on Desktop — Dark, a box from 35% across, 61% down, 29% wide and 6% high");
});

test("a page's note on a picture names the picture and where on it; its anchor carries the name", () => {
  const anchor = { on: "image", name: `pill-att://${ATT}`, shape: { shape: "box", x: 0.35, y: 0.61, w: 0.29, h: 0.06 }, title: "Q3 chart" };
  const [shown] = N.shownOf([{ id: "nte_1", version: 1, kind: "draw", anchor: JSON.stringify(anchor), body: "Tight", state: "open", created_rev: 1 }]);
  assert.equal(shown.title, "Q3 chart");
  assert.equal(N.placeWords(shown), "Q3 chart · Box (35%, 61% · 29%×6%)");
  assert.equal(N.placeWords({ anchor: { on: "image", name: `pill-att://${ATT}`, shape: { shape: "box", x: 0, y: 0, w: 1, h: 1 } }, kind: "draw", title: "Q3 chart" }), "Q3 chart · Whole image");
  assert.equal(N.placeWords({ anchor: { on: "image", name: `pill-att://${ATT}`, shape: { shape: "pin", x: 0.42, y: 0.68 } }, kind: "draw" }), "Pin (42%, 68%)");
  // Elements and the page itself read as before.
  assert.equal(N.placeWords({ anchor: null, kind: "text" }), "Whole deliverable");
  assert.equal(N.placeWords({ anchor: { on: "pdf", name: "x", page: 2 }, kind: "draw" }), "Page 2");
});

// ------------------------------------------------------------------ a picture's name, for a deliverable's notes

test("a picture inside a deliverable is noted by its name on screen: never an id or a hash, capped, one line", () => {
  assert.equal(L.imageNoteLabel("Q3 chart", `pill-att://${ATT}`), "Q3 chart");
  assert.equal(L.imageNoteLabel("Picture", `pill-att://${ATT}`), "Image", "the fallback name is no name");
  assert.equal(L.imageNoteLabel(undefined, `pill-att://${ATT}`), "Image");
  assert.equal(L.imageNoteLabel(ATT, `pill-att://${ATT}`), "Image");
  // A chip's words with the hub's mark after them keep their name (R1-P1).
  assert.equal(L.imageNoteLabel(`shot.png (${ATT})`, `pill-att://${ATT}`), "shot.png");
  assert.equal(L.imageNoteLabel("Q3 (was_01ARZ3NDEKTSV4RRFFQ69G5FA1)", "pill-wiki-asset://was_01ARZ3NDEKTSV4RRFFQ69G5FA1"), "Q3");
  assert.equal(L.withoutChipSuffix(`Desktop — Dark (${ATT})`), "Desktop — Dark");
  assert.equal(L.withoutChipSuffix("Plan (v2)"), "Plan (v2)", "only the hub's own mark goes");
  assert.equal(L.imageNoteLabel("sha256:0123456789abcdef0123", "x"), "x");
  assert.equal(L.imageNoteLabel("", "out/shots/desktop-dark.png"), "desktop-dark.png");
  assert.equal(L.imageNoteLabel("Two\nlines\t here", "x"), "Two lines here");
  assert.equal(Array.from(L.imageNoteLabel("é".repeat(400), "x")).length, 256);
});

test("each picture of one document has a name of its own, in the document's order: repeats numbered, never shared", () => {
  assert.deepEqual(L.uniqueImageLabels(["Image", "Image"]), ["Image", "Image 2"]);
  assert.deepEqual(L.uniqueImageLabels(["Desktop — Dark", "Chart", "Desktop — Dark", "Desktop — Dark"]), ["Desktop — Dark", "Chart", "Desktop — Dark 2", "Desktop — Dark 3"]);
  // A picture already called "Image 2" keeps its name; the repeat takes the next free one.
  assert.deepEqual(L.uniqueImageLabels(["Image", "Image", "Image 2"]), ["Image", "Image 3", "Image 2"]);
  assert.deepEqual(L.uniqueImageLabels(["Image", "Image"]), L.uniqueImageLabels(["Image", "Image"]), "the same list, the same names");
  const md = src("deliverables/adapters/CodeAndDocsAdapter.tsx");
  // The whole document is numbered at once (across the parts a diagram splits it into), and watched as pictures land.
  assert.match(md, /const els = \[\.\.\.root\.querySelectorAll<HTMLElement>\("\[data-note-base\]"\)\];\s*const labels = uniqueImageLabels\(/);
  assert.match(md, /watch\.observe\(el, \{ subtree: true, childList: true, attributes: true, attributeFilter: \["data-note-base"\] \}\);/);
  assert.match(md, /return \(\) => watch\.disconnect\(\);/);
  assert.doesNotMatch(md, /tries < 60/, "no frame cap: a picture read late is still found (A1-M1)");
  const img = src("md/LocalImage.tsx");
  // The picture opens with the document's own name for it, the same the deliverable's notes and Notes' pick use.
  assert.match(img, /const label = shown\?\.dataset\.noteLabel \|\| noteLabel\(\);/);
  assert.match(img, /<span class="limg-v" data-note-base=\{noteLabel\(\)\} ref=\{\(el\) => \(shown = el\)\}>/);
  assert.match(img, /<span class="limg-w" data-note-base=\{noteLabel\(\)\}>/, "counted where it stands while still read");
  assert.match(src("files/threadFile.ts"), /return \{ \.\.\.to, label: label\?\.trim\(\) \|\| imageNoteLabel\(title, name\), subjectName: name, \.\.\.t \};/);
});

test("a reply on a picture's note waits with the deliverable that keeps it; elsewhere, with the file", () => {
  const d = deliverable();
  assert.equal(B.replyKeyOf({ ...d.lend, label: "Image 2", subjectName: `pill-att://${ATT}` }), "del_01ARZ3NDEKTSV4RRFFQ69G5FA1");
  assert.equal(B.replyKeyOf({ kind: "ask", ask: "ask_1", part: "p1", subjectName: "x" }), undefined);
  assert.equal(B.replyKeyOf({ kind: "draft", thread: "thr_1", subjectName: "x" }), undefined);
  assert.equal(B.replyKeyOf(null), undefined);
  const s = src("deliverables/DeliverableSurface.tsx");
  assert.match(s, /const replyKey = \(\) => props\.replyKey \?\? props\.deliverable\.id;/);
  for (const use of [/queuedReplies\(replyKey\(\)\)/, /spokenReplies\(replyKey\(\)\)/, /reopenReplies\(replyKey\(\)\)/, /queueReplyFor\(replyKey\(\), n\.id, body, voice, reopen, attached\)/]) assert.match(s, use);
  assert.doesNotMatch(s, /(queuedReplies|spokenReplies|reopenReplies|queueReplyFor|takeBatchReplies|flushReplies)\(props\.deliverable\.id/, "never under the picture's own `local:` id");
  // A picture's own Send keeps them where they are (`noteSinkBridge`): only the deliverable's own Send takes them into
  // its batch, so a Send from the picture never takes them off the queue unsent.
  assert.match(s, /replyKey\(\) === props\.deliverable\.id \? takeBatchReplies\(replyKey\(\)\) : \{ deliverable: replyKey\(\), replies: \[\], written: \(\) => \{\}, done: \(\) => \{\} \}/);
  assert.match(src("deliverables/DeliverableView.tsx"), /replyKey=\{replyKeyOf\(noteSinkNow\(\)\)\}/);
});

test("a note's place in the rail: the picture's name gives way, its region never does", () => {
  assert.deepEqual(T.describeSelectorParts({ ...BOX, label: "Desktop — Dark" }), { name: "Desktop — Dark", token: "Box (35%, 61% · 29%×6%)" });
  assert.deepEqual(T.describeSelectorParts(PIN), { name: "", token: "Pin (42%, 68%)" });
  assert.deepEqual(T.describeSelectorParts({ kind: "text", exact: "intro" }), { name: T.describeSelector({ kind: "text", exact: "intro" }), token: "" });
  const rail = src("deliverables/notes/NotesOverlay.tsx");
  assert.match(rail, /<span class="dlv-place-n">\{row\(\)\.placeParts\.name\}<\/span>/);
  assert.match(rail, /<span class="dlv-place-t">/);
  const css = src("deliverables/deliverables.css");
  assert.match(css, /\.dlv-place-n\{flex:0 1 auto;min-width:4ch;overflow:hidden;text-overflow:ellipsis;white-space:nowrap\}/);
  assert.match(css, /\.dlv-place-t\{flex:none;white-space:pre\}/, "never cut");
  assert.match(rail, /\{row\(\)\.placeParts\.name \? `\$\{t\("deliverables\.list\.join"\)\}\$\{regionWord\(row\(\)\.placeParts\.token\)\.toLowerCase\(\)\}` : regionWord\(row\(\)\.placeParts\.token\)\}/);
  // One helper for a region's words: the chip's and the rail's never differ (M6).
  assert.match(src("attach/format.ts"), /case "box":[\s\S]{0,160}?return regionToken\(s\);/);
});

test("a chip never prints a wiki picture's address, and 'Picture' is no name (M2, M3)", () => {
  const was = "pill-wiki-asset://was_01ARZ3NDEKTSV4RRFFQ69G5FA1";
  assert.equal(F.placeOf({ on: "image", name: was }), "Picture");
  assert.equal(F.notePlace({ on: "image", name: was, shape: { shape: "box", x: 0, y: 0, w: 1, h: 1 } }), "Whole image");
  assert.equal(F.notePlace({ on: "image", name: `pill-att://${ATT}`, shape: { shape: "box", x: 0, y: 0, w: 1, h: 1 } }, "Picture"), "Whole image");
  assert.equal(F.notePlace({ on: "image", name: `pill-att://${ATT}`, shape: { shape: "box", x: 0.35, y: 0.61, w: 0.29, h: 0.06 } }, "Picture"), "Box (35%, 61% · 29%×6%)");
});

test("a picture's count in its overlay is every note on it not yet resolved, sent or waiting (M5)", async () => {
  const d = deliverable();
  const dark = { ...d.lend, label: "Image", subjectName: "pill-att://a" };
  await B.bridgeSendCommand(dark)("deliverable.note_add", { selector: BOX, body: "One" });
  await B.bridgeSendCommand(dark)("deliverable.note_add", { selector: PIN, body: "Two" });
  await B.bridgeSendCommand(dark)("deliverable.note_add", { selector: PIN, body: "Three" });
  d.notes[0].batch_state = "sent";
  d.notes[2].status = "resolved";
  assert.equal(B.noteCount(dark), 2, "a sent open note counts; a resolved one does not");
});

test("a chip's words name the picture but are never drawn as its caption (R2-P2-1)", () => {
  const chip = `shot.png (${ATT})`;
  // No caption: the words carry the hub's id; the name already says them.
  assert.equal(R.pictureCaption(chip, ""), "");
  assert.equal(R.pictureCaption("Q3 (was_01ARZ3NDEKTSV4RRFFQ69G5FA1)", ""), "");
  // Called by them on screen and in its notes, the mark gone.
  assert.equal(R.pictureLabel(chip, R.pictureCaption(chip, ""), ""), "shot.png");
  assert.equal(L.imageNoteLabel(R.pictureLabel(chip, "", ""), `pill-att://${ATT}`), "shot.png", "data-note-base");
  // Words of its own are still its caption, and its name.
  assert.equal(R.pictureCaption("Q3 chart", ""), "Q3 chart");
  assert.equal(R.pictureLabel("Q3 chart", "Q3 chart", ""), "Q3 chart");
  assert.equal(R.pictureCaption("chart.png", "chart.png"), "", "its file's name is no caption");
  assert.equal(R.pictureLabel(ATT, "", ""), "Picture", "an id alone is no name");
  const img = src("md/LocalImage.tsx");
  assert.match(img, /return pictureCaption\(props\.caption\?\.trim\(\) \|\| meta\(\)\?\.caption \|\| props\.alt\.trim\(\) \|\| meta\(\)\?\.alt \|\| "", name\(\)\);/);
  assert.match(img, /return pictureLabel\(props\.alt\.trim\(\) \|\| meta\(\)\?\.alt \|\| "", caption\(\), name\(\)\);/);
});

test("a repeat's number never takes a name past NAME_MOST characters (R2-M2)", () => {
  const long = "x".repeat(256);
  const [a, b, c] = L.uniqueImageLabels([long, long, long]);
  assert.equal(a, long);
  assert.equal(Array.from(b).length, 256);
  assert.ok(b.endsWith(" 2") && c.endsWith(" 3"), `${b.slice(-4)} ${c.slice(-4)}`);
  assert.notEqual(b, c);
  const e = "é".repeat(256);
  assert.equal(Array.from(L.uniqueImageLabels([e, e])[1]).length, 256, "counted in code points");
});

test("a page's picture is found by its address however it is written (R2-M3)", () => {
  const want = R.pictureKey(`pill-att://${ATT}`);
  assert.equal(want, `att:${ATT}`);
  assert.equal(R.pictureKey(ATT), want, "a bare att_");
  assert.equal(R.pictureKey(`PILL-ATT://${ATT}`), want, "the scheme in capitals");
  assert.equal(R.pictureKey(`pill-att://${ATT}/`), want, "a trailing /");
  assert.equal(R.pictureKey("pill-wiki-asset://was_01ARZ3NDEKTSV4RRFFQ69G5FA1/"), "was:was_01ARZ3NDEKTSV4RRFFQ69G5FA1");
  assert.equal(R.pictureKey("out/chart.png"), "file:out/chart.png");
  assert.notEqual(R.pictureKey("pill-att://att_01ARZ3NDEKTSV4RRFFQ69G5FA2"), want);
  const review = src("review/Review.tsx");
  assert.match(review, /const want = pictureKey\(name\);[\s\S]{0,200}?if \(src !== null && pictureKey\(src\) === want\) return host;/);
  // The picked ring stays when the overlay closed hands the picture the focus (R2-M1).
  assert.match(src("design/no-focus-outline.css"), /\.dla-md-body \.limg-v\[data-picked\] \.limg-b:is\(:focus,:focus-visible\)\{outline:2px solid var\(--u-text\) !important\}/);
});

// ------------------------------------------------------------------ a Markdown deliverable's pictures

/** A deliverable's notes as its surface reads them, and every command sent. */
function deliverable() {
  const notes = [];
  const sent = [];
  let n = 0;
  const send = async (name, args) => {
    sent.push([name, args]);
    if (name === "deliverable.note_add") {
      const id = `dnt_${++n}`;
      notes.push({ id, deliverable: args.deliverable, revision: args.revision ?? "", selector: args.selector, body: args.body, author: ME, status: "open", batch_state: "draft", remap_state: "exact", created_at: n, updated_at: n, rev: n, created_rev: n });
      return { note: { id } };
    }
    return {};
  };
  return { notes, sent, lend: { kind: "deliverable", deliverable: "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", revision: "drv_7", notes: () => notes, send } };
}

test("a note on a picture inside a Markdown deliverable goes on the deliverable: a geometry named by the picture, never `whole`", async () => {
  const d = deliverable();
  const sink = { ...d.lend, label: "Desktop — Dark", subjectName: `pill-att://${ATT}`, title: "Desktop — Dark" };
  const send = B.bridgeSendCommand(sink);
  // The overlay's own surface names its local file and no revision: the deliverable's are put in their place.
  await send("deliverable.note_add", { deliverable: "local:Desktop — Dark.png", selector: BOX, body: "Too tight" });
  await send("deliverable.note_add", { deliverable: "local:x", selector: PIN, body: "This dot" });
  await send("deliverable.note_add", { deliverable: "local:x", selector: { kind: "whole" }, body: "All of it" });
  assert.deepEqual(
    d.sent.map(([name, a]) => [name, a.deliverable, a.revision, a.selector]),
    [
      ["deliverable.note_add", "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "drv_7", { ...BOX, label: "Desktop — Dark" }],
      ["deliverable.note_add", "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "drv_7", { ...PIN, label: "Desktop — Dark" }],
      ["deliverable.note_add", "del_01ARZ3NDEKTSV4RRFFQ69G5FA1", "drv_7", { kind: "geometry", x: 0, y: 0, w: 1, h: 1, label: "Desktop — Dark" }],
    ],
  );
  for (const [, a] of d.sent) assert.equal(T.validateSelector(a.selector).ok, true, JSON.stringify(a.selector));
  // How the deliverable's own Notes say them.
  assert.deepEqual(d.notes.map((n) => T.describeSelector(n.selector)), ["Desktop — Dark · Box (35%, 61% · 29%×6%)", "Desktop — Dark · Pin (42%, 68%)", "Desktop — Dark · Whole image"]);
});

test("the picture opened again shows its own notes from the deliverable, where they were made; another picture's never", async () => {
  const d = deliverable();
  const dark = { ...d.lend, label: "Desktop — Dark", subjectName: "pill-att://a" };
  const light = { ...d.lend, label: "Desktop — Light", subjectName: "pill-att://b" };
  await B.bridgeSendCommand(dark)("deliverable.note_add", { selector: BOX, body: "Dark box" });
  await B.bridgeSendCommand(light)("deliverable.note_add", { selector: BOX, body: "Light box" });
  await B.bridgeSendCommand(dark)("deliverable.note_add", { selector: { kind: "whole" }, body: "Dark whole" });
  // A note on the document's words, never on a picture.
  d.notes.push({ ...d.notes[0], id: "dnt_doc", selector: { kind: "text", exact: "intro" }, body: "Doc note" });
  const onDark = B.bridgedNotes(dark, { deliverable: "local:x", me: ME });
  assert.deepEqual(onDark.map((n) => [n.body, n.selector]), [["Dark box", BOX], ["Dark whole", { kind: "whole" }]]);
  assert.deepEqual(B.bridgedNotes(light, { deliverable: "local:y", me: ME }).map((n) => n.body), ["Light box"]);
  assert.equal(B.noteCount(dark), 2);
  assert.equal(B.noteCount(light), 1);
  // Its words changed and discarded as the deliverable's own; another picture's note (or the document's) is not its to change.
  const send = B.bridgeSendCommand(dark);
  await send("deliverable.note_update", { note: onDark[0].id, body: "Darker" });
  assert.deepEqual(d.sent.at(-1), ["deliverable.note_update", { note: onDark[0].id, body: "Darker" }]);
  await assert.rejects(send("deliverable.note_update", { note: "dnt_doc", body: "x" }), new RegExp(`^Error: ${B.notHere()}$`));
  await assert.rejects(send("deliverable.note_discard", { note: d.notes[1].id }), new RegExp(`^Error: ${B.notHere()}$`));
  await send("deliverable.note_discard", { note: onDark[1].id });
  assert.equal(d.sent.at(-1)[0], "deliverable.note_discard");
  // Sent with the deliverable's own notes, from its Notes: never from the picture.
  const before = d.sent.length;
  await send("deliverable.note_send_batch", { deliverable: "local:x", notes: [onDark[0].id] });
  assert.equal(d.sent.length, before, "nothing sent from the picture");
  assert.notEqual(B.noteSinkKey(dark), B.noteSinkKey(light));
});

test("the deliverable lends its notes only where they can be written, and its Markdown hands them to its pictures", () => {
  const surface = src("deliverables/DeliverableSurface.tsx");
  assert.match(surface, /if \(!send \|\| !notesCanWrite\(\) \|\| !HUB_DELIVERABLE\.test\(props\.deliverable\.id\)\) return null;/);
  assert.match(surface, /const HUB_DELIVERABLE = \/\^del_\[0-9A-HJKMNP-TV-Z\]\{26\}\$\/;/);
  assert.match(surface, /get imageNotes\(\) \{\s*return imageNotes\(\);/);
  const md = src("deliverables/adapters/CodeAndDocsAdapter.tsx");
  assert.match(md, /<Words text=\{p\.text\} hubImages project=\{props\.deliverable\.project \?\? undefined\} noteTo=\{pictureNotes\(\)\} \/>/);
  // A note on a picture picked in the deliverable's Notes brings the picture into view, marked.
  assert.match(md, /p\.setAttribute\("data-picked", ""\);/);
  assert.match(md, /scrollIntoView\?\.\(\{ block: "center"/);
  assert.match(src("md/LocalImage.tsx"), /<span class="limg-v" data-note-base=\{noteLabel\(\)\} ref=\{\(el\) => \(shown = el\)\}>/);
  // The picked ring frames the picture itself, never its caption (Hive P2-1).
  assert.match(src("deliverables/adapters/adapters.css"), /\.dla-md-body \.limg-v\[data-picked\] \.limg-b\{outline:2px solid var\(--u-text\);outline-offset:2px\}/);
});

// ------------------------------------------------------------------ a page's pictures

test("a note on a picture in a live page with no part to answer is the page's own, named and placed on the picture", async () => {
  globalThis.__pg.notes.length = 0;
  let changed = 0;
  const sink = { kind: "page", page: "pag_1", version: 2, onChanged: () => changed++, subjectName: `pill-att://${ATT}`, title: "Q3 chart" };
  const send = B.bridgeSendCommand(sink, undefined, { picture: true });
  const out = await send("deliverable.note_add", { selector: BOX, body: "Too tight" });
  assert.equal(out.note.id, "nte_1");
  assert.deepEqual(globalThis.__pg.added.at(-1), { page: "pag_1", version: 2, anchor: { on: "image", name: `pill-att://${ATT}`, shape: { shape: "box", x: 0.35, y: 0.61, w: 0.29, h: 0.06 }, title: "Q3 chart" }, text: "Too tight" });
  assert.equal(changed, 1);
  const listed = B.bridgedNotes(sink, { deliverable: "local:x", me: ME });
  assert.deepEqual(listed.map((n) => [n.body, n.selector]), [["Too tight", BOX]]);
  assert.equal(B.noteCount(sink), 1);
  // Another version of the page, or another picture: not this one's.
  assert.equal(B.noteCount({ ...sink, version: 3 }), 0);
  assert.equal(B.noteCount({ ...sink, subjectName: "pill-att://other" }), 0);
  // A refused note says why, and is never listed.
  await assert.rejects(send("deliverable.note_add", { selector: PIN, body: "refuse" }), /too many open notes/);
  assert.equal(B.noteCount(sink), 1);
  // Discarded: dismissed on the page.
  await send("deliverable.note_discard", { note: "nte_1" });
  assert.deepEqual(globalThis.__pg.dismissed, ["nte_1"]);
  assert.equal(B.noteCount(sink), 0);
  assert.equal(changed, 2);
});

// ------------------------------------------------------------------ where each document's pictures take notes

test("every Markdown host of an ask, a page, a notice and a deliverable says where its pictures' notes go", () => {
  const words = src("md/Words.tsx");
  assert.match(words, /still: told\.stillImages,\s*noteTo: \(\) => given\(\)\.noteTo,/, "hub pictures take the words' noteTo");
  assert.match(src("md/LocalImage.tsx"), /const notesTo = \(\): PictureNotesTo => \(props\.noteTo !== undefined \? props\.noteTo : draft\(\)\);/);
  assert.match(src("md/LocalImage.tsx"), /showFile\(\{ kind: "local", blob, name: file \|\| "Picture" \}, notesTo\(\),/);
  assert.match(src("review/Review.tsx"), /stillImages=\{props\.still\} noteTo=\{props\.noteTo\} \/>/);
  const page = src("asks/PageReview.tsx");
  assert.match(page, /if \(!canNote\(\)\) return null;/, "a page only read takes no notes on its pictures");
  assert.match(page, /if \(to && typeof to === "object" && to\.kind === "ask"\) return to;\s*return \{ kind: "page", page: props\.page, version: viewed\(\) \};/);
  assert.match(page, /noteTo=\{pictureNotes\(\)\} \/>/);
  assert.match(page, /<PageReview page=\{props\.page\} id=\{`\$\{props\.id\}-ev`\} live=\{props\.live\} full watch=\{props\.watch\} ask=\{props\.ask\} noteTo=\{props\.noteTo \?\? null\} \/>/, "a page the ask brings");
  assert.match(src("asks/AskView.tsx"), /<PageView page=\{pg\}.*ask=\{props\.id\} noteTo=\{noteTo\(\)\} \/>/, "opened on the ask's own screen");
  assert.match(src("asks/AskCard.tsx"), /noteTo=\{\{ kind: "ask", ask: props\.ask, part: id\(\) \}\} \/>/);
  assert.match(src("asks/Questions.tsx"), /noteTo=\{\{ kind: "ask", ask: askId\(\), part: pid\(\) \}\} \/>/);
  assert.match(src("asks/ReviewBlocks.tsx"), /ask=\{props\.at\.ask\} noteTo=\{sinkOf\(props\.at\)\} \/>/);
  assert.equal((src("asks/Ledger.tsx").match(/noteTo=\{props\.noteTo \?\? null\}/g) ?? []).length, 2, "both of the ledger's words");
  assert.match(src("asks/AskView.tsx"), /changesOpen=\{changesOpen\(\)\} noteTo=\{noteTo\(\)\} glance=\{glance\(\)\}/);
  assert.match(src("asks/NoticeView.tsx"), /hubImages project=\{str\(n\(\)\.project\) \|\| undefined\} noteTo=\{picturesNoteTo\(\)\} \/>/);
  assert.match(src("asks/NoticeDetailSheet.tsx"), /hubImages project=\{props\.project \|\| undefined\} noteTo=\{picturesNoteTo\(\)\} \/>/);
  // The overlay takes a page's and a deliverable's notes as it takes an ask's and a draft's.
  const files = src("files/threadFile.ts");
  assert.match(files, /case "page":\s*return \{ kind: "page", page: to\.page, version: to\.version,/);
  assert.match(files, /case "deliverable":\s*return \{ \.\.\.to, label: label\?\.trim\(\) \|\| imageNoteLabel\(title, name\), subjectName: name, \.\.\.t \};/);
});

// ------------------------------------------------------------------ a read-only surface with no notes

test("a read-only surface with no notes offers no Notes: no button at any width, never a rail opened by default", () => {
  const s = src("deliverables/DeliverableSurface.tsx");
  assert.match(s, /const notesCanWrite = \(\) => notesWritable\(\) && \(!readOnly\(\) \|\| props\.revision\?\.state === "proposed"\);/);
  assert.match(s, /const offersNotes = \(\) => notesCanWrite\(\) \|\| live\(\)\.length > 0;/);
  assert.match(s, /<Show when=\{chrome\(\)\.right\.includes\("notes"\) && offersNotes\(\)\}>/, "the bar's Notes, on every placement");
  assert.match(s, /const notesShown = \(\) => notesOpen\(\) && offersNotes\(\) && props\.placement !== "inline"/, "no empty rail or sheet");
  assert.match(s, /if \(!offers && untrack\(notesOpen\)\) setNotesOpen\(false\);/, "Expanded's own default never leaves it open");
  // data-notes and the rail share one truth: Compare (and Inline) never reserve an empty Notes column.
  assert.match(s, /const notesShown = \(\) => notesOpen\(\) && offersNotes\(\) && props\.placement !== "inline" && props\.placement !== "compare";/);
  assert.match(s, /data-notes=\{notesShown\(\) \? "open" : "closed"\}/);
  assert.doesNotMatch(s, /data-notes=\{notesOpen\(\)/, "never a second, looser rule for data-notes");
  assert.match(s, /writable=\{notesCanWrite\(\)\}/);
  // Never armed with no rail, never a dot on a button that writes nothing, never opened by default (R1-P2-2).
  assert.match(s, /const annotating = \(\) => notesShown\(\) && notesCanWrite\(\);/);
  assert.match(s, /const anchoredAway = \(\) => [^;]*notesCanWrite\(\)[^;]*;/);
  assert.equal((s.match(/!untrack\(\(\) => props\.note\) && untrack\(offersNotes\)\) setNotesOpen\(defaultNotesOpen\(/g) ?? []).length, 2);
});

// ------------------------------------------------------------------ a picture's tray: its own replies, never a Send (#49019)

test("a picture whose replies wait with its deliverable counts only its own, and its tray never sends (M2)", () => {
  const s = src("deliverables/DeliverableSurface.tsx");
  assert.match(s, /const delegatedReplies = \(\) => replyKey\(\) !== props\.deliverable\.id;/);
  // Scoped to the notes this picture shows: the deliverable's own notes' replies, and its other pictures', stay out; and one on its
  // way in a send waits no more (Wave E2).
  assert.match(s, /const replies = createMemo<QueuedReplies>\(\(\) => \{\s*const q = queuedReplies\(replyKey\(\)\);\s*const going = replying\(\);\s*let all = q;\s*if \(going\.size\) \{[^{}]*all = left;\s*\}\s*if \(all\.size === 0\) return all;\s*const here = new Set\(live\(\)\.map\(\(n\) => n\.id\)\);\s*(?:\/\/[^\n]*\s*)?const unnamed = \(id: string\) => !delegatedReplies\(\) && isOptimisticNote\(id\) && !gone\(\)\.has\(id\);\s*return new Map\(\[\.\.\.all\]\.filter\(\(\[id\]\) => here\.has\(id\) \|\| unnamed\(id\)\)\);\s*\}\);/);
  assert.ok(s.indexOf("const replies = createMemo") > s.indexOf("const live = createMemo"), "read after the notes it is scoped to");
  // The summary, the send's check and Notes' Ready to send all read the scoped list.
  assert.match(s, /traySummary\(parts\(\)\.drafts\.length, pendingEdits\(\), editNoun\(\), repliesGoing\(\)\)/);
  assert.match(s, /const repliesGoing = \(\) => \{[^}]*return \[\.\.\.replies\(\)\.keys\(\)\]\.filter\(/);
  assert.match(s, /const more = !!text\.trim\(\) \|\| starting \|\| replies\(\)\.size > 0/);
  assert.match(s, /replies=\{replies\(\)\}/);
  // The tray says what waits and offers no Send (nor Start thread): the deliverable's own Send carries them.
  assert.match(s, /readOnly=\{!notesWritable\(\) \|\| delegatedReplies\(\) \|\| context\(\) === "ask" \|\| \(context\(\) === "notice" && !sendsBack\(\)\)\}/);
  assert.match(s, /replyKey\(\) === props\.deliverable\.id \? takeBatchReplies\(replyKey\(\)\) :/);
  // No second tray beside the overlay's own foot (its count and Done): a host's foot draws the tray only for a notice
  // that sends back, never for a picture whose replies wait with its deliverable (#49019 R1 P1-1).
  assert.doesNotMatch(s, /foot && delegatedReplies\(\)/);
  assert.match(s, /<div class=\{\["dlv-foot dlv-host-foot", \{ "has-tray": sendsBack\(\) && !!summary\(\) \}\]\}>\s*\{\/\*[^*]*\*\/\}\s*<Show when=\{sendsBack\(\) && summary\(\)\}>\{tray\(\)\}<\/Show>/);
});

test("only a picture is counted by the document: a file that is no picture has no data-note-base, linked or not (M3)", () => {
  const img = src("md/LocalImage.tsx");
  assert.match(img, /<span class="limg-x">\{drawnName\(label\(\)\)\}<\/span>/);
  assert.doesNotMatch(img, /class="lk limg-f"[^>]*data-note-base/);
  // Every state of a picture is counted where it stands: shown, linked, still read, failed, refused inside a link.
  assert.equal((img.match(/data-note-base=\{noteLabel\(\)\}/g) ?? []).length, 4);
  assert.match(img, /<span class="limg-x limg-xl" data-note-base=\{noteLabel\(\)\}/);
  // Its tile, held, loading or failed, is drawn by `PictureTile`, which marks it with what it is given.
  assert.match(img, /<PictureTile[^/]*noteBase=\{noteLabel\(\)\}\s*\/>/);
  assert.match(src("md/PictureTile.tsx"), /class="limg-err"\s*data-note-base=\{props\.noteBase\}/);
  assert.match(img, /<span class="limg-v limg-l" data-note-base=\{noteLabel\(\)\}>/);
  // One doc comment on the component, no orphan before it (M5).
  assert.doesNotMatch(img, /An attachment's id, or a wiki picture's, is never words on screen/);
  assert.doesNotMatch(img, /\*\/\n\/\*\*\n \* `wiki`/);
});

test("the Markdown layer never reads the deliverables layer: the chip's mark is the pure file links' own (M5)", async () => {
  const ref = src("md/imageRef.ts");
  assert.doesNotMatch(ref, /from "\.\.\/deliverables\//);
  assert.match(ref, /import \{[^}]*\bwithoutChipSuffix\b[^}]*\} from "\.\.\/files\/fileLinks";/);
  assert.doesNotMatch(ref, /CHIP_SUFFIX|const withoutChipSuffix/);
  const label = src("deliverables/imageNoteLabel.ts");
  assert.match(label, /import \{ withoutChipSuffix \} from "\.\.\/files\/fileLinks";/);
  assert.match(label, /export \{ withoutChipSuffix \};/);
  assert.doesNotMatch(label, /CHIP_SUFFIX/);
  const links = src("files/fileLinks.ts");
  assert.match(links, /export const withoutChipSuffix = /);
  // The hub's own id shape (a ULID's first character is 0-7), as every recogniser on the way to a frame reads it.
  assert.match(links, /const CHIP_SUFFIX = \/\\s\*\\\(\(\?:att\|was\)_\[0-7\]\[0-9A-HJKMNP-TV-Z\]\{25\}\\\)\\s\*\$\/;/);
  assert.doesNotMatch(links, /^import /m, "still pure: no imports");
  const FL = await load("files/fileLinks");
  const WAS = "was_01ARZ3NDEKTSV4RRFFQ69G5FA1";
  assert.equal(FL.withoutChipSuffix(`shot.png (${ATT})`), "shot.png");
  assert.equal(FL.withoutChipSuffix(`Q3 (${WAS})`), "Q3");
  // Not an id the hub would make (its first character past 7): words, kept.
  assert.equal(FL.withoutChipSuffix("shot.png (att_8ARZ3NDEKTSV4RRFFQ69G5FA1)"), "shot.png (att_8ARZ3NDEKTSV4RRFFQ69G5FA1)");
  assert.equal(FL.withoutChipSuffix("Plan (v2)"), "Plan (v2)");
  assert.equal(L.withoutChipSuffix(`Desktop — Dark (${ATT})`), "Desktop — Dark", "still named from the deliverables layer");
  assert.equal(R.pictureLabel(`shot.png (${ATT})`, "", ""), "shot.png", "and from the Markdown layer");
});
