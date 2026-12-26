// DL-2C follow-up (`waves/active #30585`), checked with no page where the code is pure and by its sources where it is wiring:
//
//   - R1 `listAllNotes`: pages read on `after` each page's `next_after`, each note once, at most `NOTES_PAGES_MOST`; a hub
//     that predates pages (no `more`) or ignores `after` ends it. `DeliverableView` reads the reader's drafts alone too.
//   - R2 `planSendUpdates` carries the steer words as `text`; `sendTextAware` sends a batch again without `text` on a hub
//     that refuses it (`TEXT_UNSENT` on its output, never again on that line); the surface sends the words on their own
//     only then.
//   - R3 `overLineCap`: 1 MiB of SVG and text, 8 MiB of pictures, Office files and PDFs, 32 MiB of anything else; preview
//     reads over the line are read whole up to it, and by range past it (a revision said too large is never read whole),
//     downloads never held to it.
//   - R5 `workbookOrder` / `findWordsAcross`; R6 AskPin's Compare sides and the banner's actions in an ask; R7
//     `findNodeDeliverable` and Files' reader; R8 the stepper's change on the main side; R9 no thread's line (#37267), the dead
//     `code[data-file]` rules and Reply's words.

import { beforeEach, describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const src = (p) => readFileSync(resolve(SRC, p), "utf8");

const STUBS = {
  "../sync":
    "const read = (...a) => globalThis.__dl.read(...a); const send = () => ({ answer: Promise.reject(new Error('no line')) }); const status = () => ({ activeRouteKind: 'relay', activeRouteId: 'r', routes: [{ id: 'r', kind: 'relay', url: 'relay:x' }] }); const link = () => 1; const lineTakesBytes = () => false; const mayCrossRelay = () => true; const the = () => ({ files: (ask) => globalThis.__dl.files(ask) });",
  "../attach/transfer": "const uploadFile = () => Promise.reject(new Error('no upload')); const bytesOfBase64 = () => new Uint8Array(0); class ReadStopped extends Error { constructor() { super('Stopped reading'); this.name = 'ReadStopped'; } }",
  "../md/imageRef": "const SVG_MOST = 4 << 20;",
  "../files/threadFile":
    "const readKept = async (thread, attachment, opts = {}) => globalThis.__dl.kept(thread, attachment, opts); const readWholeBlob = async (thread, path, opts) => (globalThis.__dl.calls.push(['whole', path, opts?.most]), opts?.most !== undefined && globalThis.__dl.size > opts.most ? Promise.reject(new Error('Too large to show')) : { blob: new Blob(['node']) });",
};
const [bridge, compat, notesModel, sheetModel, held] = await loadMany(["deliverables/hubBridge", "deliverables/holdCompat", "deliverables/notes/notesModel", "deliverables/office/sheetEditorModel", "deliverables/localBytes"], STUBS);

const MiB = 1 << 20;

/** The world: what a kept file's head says (its size and type) and what was asked of it. */
function world({ size = 10, keptSize = size, mime = "application/octet-stream" } = {}) {
  globalThis.location = { origin: "https://app.pill.link", protocol: "https:" };
  globalThis.__dl = {
    calls: [],
    size,
    // A range read's blocks: never a stream ticket through a relay.
    read: async (name, args) => {
      if (name !== "attachment.file") throw new Error("no ticket");
      globalThis.__dl.calls.push(["block", args.attachment, args.offset]);
      return { bytes: new Uint8Array(Math.min(args.length, keptSize - args.offset)), size: keptSize, media_type: mime };
    },
    files: async (ask) => {
      globalThis.__dl.calls.push(["block", ask.path, ask.offset]);
      return { piece: { size, bytes: new Uint8Array(Math.min(ask.length, size - ask.offset)), node: "nod_1" } };
    },
    kept: async (thread, attachment, opts) => {
      const head = { name: "f", mime, size: keptSize };
      const wants = opts.more ? opts.more(head) : true;
      globalThis.__dl.calls.push(["kept", attachment, !!opts.more, wants]);
      return { ...head, blob: new Blob([wants ? "x".repeat(4) : "x"]), complete: wants };
    },
  };
}

describe("R3 over-the-line preview caps", () => {
  beforeEach(() => world());
  test("overLineCap: 1 MiB of SVG and text, 8 MiB of pictures, models, Office and PDF, 32 MiB of the rest", () => {
    const cap = bridge.overLineCap;
    // Step 3 ruling N1: an SVG to SVG_MOST (4 MiB), structured data with pictures and documents at 8 MiB.
    for (const [name, type] of [["a.svg", null], ["x", "image/svg+xml"]]) assert.equal(cap(name, type), 4 * MiB, `${name} ${type}`);
    for (const [name, type] of [["main.rs", null], ["notes.md", null], ["d.diff", null], ["p.html", null], ["x", "text/plain"]]) assert.equal(cap(name, type), MiB, `${name} ${type}`);
    for (const [name, type] of [["t.json", null], ["t.csv", null], ["t.tsv", null], ["l.ndjson", null], ["r.sarif", null], ["m.glb", null], ["part.stl", null], ["a.png", null], ["x", "image/jpeg"], ["r.pdf", null], ["Q3.xlsx", null], ["memo.docx", null], ["deck.pptx", null], ["old.doc", null], ["x", "application/vnd.oasis.opendocument.text"]]) assert.equal(cap(name, type), 8 * MiB, `${name} ${type}`);
    for (const [name, type] of [["clip.mp4", null], ["a.mp3", null], ["db.sqlite", null], ["x.bin", null], [null, null], ["x", "application/zip"]]) assert.equal(cap(name, type), 32 * MiB, `${name} ${type}`);
  });

  /** An address read by range, one block in: nothing whole, its size known; let go with `dropLocalFile`. */
  const ranged = async (a, size, blocks) => {
    assert.match(a.url, /^local:range-\d+$/);
    assert.deepEqual([a.local, a.stream], [true, true]);
    assert.deepEqual(globalThis.__dl.calls.filter(([k]) => k === "block"), blocks);
    assert.equal((await held.localRangeOf(a.url).probe()).size, size);
    held.dropLocalFile(a.url);
    assert.equal(held.localRangeOf(a.url), null);
  };

  test("a machine's file over the line past its cap is read by range; a download is any size", async () => {
    world({ size: 2 * MiB });
    const shown = await bridge.nodeFileAddress("nod_1", "/w/main.rs");
    assert.deepEqual(globalThis.__dl.calls[0], ["whole", "/w/main.rs", MiB]);
    await ranged(shown, 2 * MiB, [["block", "/w/main.rs", 0]]);
    const a = await bridge.nodeFileAddress("nod_1", "/w/main.rs", null, {}, "attachment");
    assert.equal(a.local, true);
    assert.deepEqual(globalThis.__dl.calls.at(-1), ["whole", "/w/main.rs", undefined], "a download is never capped");
    await bridge.nodeFileAddress("nod_1", "/w/photo.png");
    assert.deepEqual(globalThis.__dl.calls.at(-1), ["whole", "/w/photo.png", 8 * MiB]);
  });

  test("a kept file is read no further than its first piece once it says it is past its cap, then by range", async () => {
    world({ keptSize: 9 * MiB, mime: "application/pdf" });
    const shown = await bridge.keptFileAddress("att_1", "thr_1", "r.pdf");
    assert.deepEqual(globalThis.__dl.calls[0], ["kept", "att_1", true, false]);
    await ranged(shown, 9 * MiB, [["block", "att_1", 0]]);
    world({ keptSize: 7 * MiB, mime: "application/pdf" });
    assert.equal((await bridge.keptFileAddress("att_1", "thr_1", "r.pdf")).local, true);
    world({ keptSize: 64 * MiB, mime: "video/mp4" });
    assert.equal((await bridge.keptFileAddress("att_1", "thr_1", "clip.mp4", {}, "attachment")).local, true, "a download reads it all");
    assert.deepEqual(globalThis.__dl.calls.at(-1), ["kept", "att_1", false, true]);
  });

  test("a video with no player that reads a range is read whole when opened, never for a card; a drag out's own most and a first block that fails stay refused", async () => {
    world({ keptSize: 64 * MiB, mime: "video/mp4" });
    const played = await bridge.keptFileAddress("att_1", "thr_1", "clip.mp4");
    assert.match(played.url, /^blob:/);
    assert.deepEqual(globalThis.__dl.calls.at(-1), ["kept", "att_1", false, true], "all of it");
    held.dropLocalFile(played.url);
    await assert.rejects(bridge.keptFileAddress("att_1", "thr_1", "clip.mp4", { card: true }), /Too large to show/);
    await assert.rejects(bridge.keptFileAddress("att_1", "thr_1", "page.html", { most: MiB, noProbe: true }, "attachment"), /Too large to show/);
    world({ size: 2 * MiB });
    await assert.rejects(bridge.nodeFileAddress("nod_1", "/w/main.rs", null, { most: MiB }), /Too large to show/);
    globalThis.__dl.files = async () => {
      throw new Error("Studio is offline");
    };
    await assert.rejects(bridge.nodeFileAddress("nod_1", "/w/main.rs"), /Studio is offline/);
    let gone = false;
    world({ size: 2 * MiB });
    const files = globalThis.__dl.files;
    globalThis.__dl.files = async (ask) => ((gone = true), files(ask));
    await assert.rejects(bridge.nodeFileAddress("nod_1", "/w/main.rs", null, { stopped: () => gone }), /Stopped reading/);
  });

  test("a 14.8 MB page over the line: shown by range with no whole read; in a card never read whole past the cap", async () => {
    const size = 14_800_000;
    world({ keptSize: size, mime: "text/html" });
    const d = { id: "del_1", name: "labels.html", media_type: "text/html", head_revision: "rev_1", source: { kind: "artifact", attachment: "att_s" } };
    const rev = { id: "rev_1", byte_size: size, content_ref: { kind: "attachment", attachment: "att_1" } };
    const signal = new AbortController().signal;
    const a = await bridge.fileAddressOf(d, rev, undefined, { mediaType: "text/html" });
    assert.deepEqual(globalThis.__dl.calls, [["block", "att_1", 0]], "one block of it, nothing whole");
    assert.equal((await held.readHeldBounded(a.url, 32 * MiB, signal)).bytes.length, size, "read whole once it is asked for");
    held.dropLocalFile(a.url);
    globalThis.__dl.calls.length = 0;
    const card = await bridge.fileAddressOf(d, rev, undefined, { mediaType: "text/html", card: true });
    assert.deepEqual(await held.readHeldBounded(card.url, 32 * MiB, signal), { s: "big", size });
    assert.deepEqual(globalThis.__dl.calls, [["block", "att_1", 0]]);
    held.dropLocalFile(card.url);
  });

  test("a 3D model or a data file past its cap is read whole once its viewer asks, said as it comes in; never in a card", async () => {
    const signal = new AbortController().signal;
    for (const [name, mime, size] of [["part.glb", "model/gltf-binary", 40 * MiB], ["orders.csv", "text/csv", 9 * MiB], ["log.ndjson", "application/x-ndjson", 9 * MiB]]) {
      world({ keptSize: size, mime });
      const card = await bridge.keptFileAddress("att_1", "thr_1", name, { mediaType: mime, card: true });
      assert.deepEqual(await held.readHeldBounded(card.url, Infinity, signal), { s: "big", size }, name);
      assert.deepEqual(globalThis.__dl.calls.filter(([k]) => k === "block"), [["block", "att_1", 0]], `${name}: its first block alone`);
      held.dropLocalFile(card.url);
      const a = await bridge.keptFileAddress("att_1", "thr_1", name, { mediaType: mime });
      const said = [];
      const got = await held.readHeldBounded(a.url, Infinity, signal, (p) => said.push(p));
      assert.equal(got.bytes.length, size, name);
      assert.deepEqual(said.at(-1), { loaded: size, total: size }, name);
      held.dropLocalFile(a.url);
    }
    // A picture past its cap is still read whole as it mounts.
    world({ keptSize: 9 * MiB, mime: "image/png" });
    const picture = await bridge.keptFileAddress("att_1", "thr_1", "a.png", { mediaType: "image/png" });
    assert.equal((await held.readHeldBounded(picture.url, 32 * MiB, signal)).s, "ok");
    held.dropLocalFile(picture.url);
  });

  test("one rule for a file's size: what loadReason says is a size limit is what offers no Try again", () => {
    const explorer = src("files/explorer.ts");
    assert.match(explorer, /The one rule for it/);
    for (const why of ["Too large to show", "that file is over 25 MiB: read it in pieces, with `offset` and `length`", "The file is over 64 MiB", "/w/a.html: is over 8 MiB"]) {
      assert.equal(bridge.loadReason(why), "It is past the hub's size limit.", why);
      assert.equal(bridge.troubleDownloads(why), true, why);
    }
    assert.notEqual(bridge.loadReason("/too large/b.html: Permission denied (os error 13)"), "It is past the hub's size limit.", "a path is never read as the reason");
  });

  test("troubleDownloads: a size, an address that ran out or no known reason; never a file a download can't reach either", () => {
    for (const why of ["Too large to show", "that file is over 25 MiB: read it in pieces, with `offset` and `length`", "The file's address ran out. Try again.", "The file did not load (500)"]) assert.equal(bridge.troubleDownloads(why), true, why);
    for (const why of [null, "", "offline", "the line dropped", "Studio is offline", "no file is kept under that id", "/w/a: Permission denied (os error 13)", bridge.OVER_LINE_REFUSAL, "that file is kept on another machine"]) assert.equal(bridge.troubleDownloads(why), false, String(why));
  });

  test("a revision its record says is large is never read whole before the surface mounts; fallbackRead stays uncapped", async () => {
    world({ keptSize: 3 * MiB });
    const d = { id: "del_1", name: "notes.md", media_type: "text/markdown", head_revision: "rev_2", source: { kind: "artifact", attachment: "att_s" } };
    const rev = { id: "rev_2", byte_size: 3 * MiB, content_ref: { kind: "attachment", attachment: "att_2" } };
    await ranged(await bridge.fileAddressOf(d, rev), 3 * MiB, [["block", "att_2", 0]]);
    assert.equal(globalThis.__dl.calls.length, 1, "its first block alone crossed the line");
    const blob = await bridge.readOverLine({ kind: "deliverable_revision", deliverable: "del_1", revision: "rev_2" }, rev, d);
    assert.ok(blob.size > 0, "a download's read (no `most`) is any size");
    assert.equal(bridge.loadReason("Too large to show"), "It is past the hub's size limit.");
  });

  test("DeliverableView's fallbackRead passes no cap", () => {
    const view = src("deliverables/DeliverableView.tsx");
    const at = view.indexOf("fallbackRead: () =>");
    assert.ok(at > 0);
    const fallback = view.slice(at, view.indexOf("});", at));
    assert.match(fallback, /readOverLine\(\{ kind: "node"[\s\S]*?\}, null, null, \{ stopped, onProgress \}\)/, "its Cancel and its bar, no most");
    assert.doesNotMatch(fallback, /\bmost\b/);
  });
});

describe("R1 notes past one page", () => {
  const notes = (from, n) => Array.from({ length: n }, (_, i) => ({ id: `dnt_${String(from + i).padStart(4, "0")}` }));
  test("pages are read on after each next_after, each note once", async () => {
    const asked = [];
    const all = notes(0, 230);
    const read = async (_d, a) => {
      asked.push(a.after ?? null);
      const start = a.after ? all.findIndex((n) => n.id === a.after) + 1 : 0;
      const page = all.slice(start, start + 100);
      const more = start + 100 < all.length;
      return { notes: page, more, ...(more ? { next_after: page.at(-1).id } : {}) };
    };
    const got = await bridge.listAllNotes("del_1", { limit: 100 }, read);
    assert.equal(got.notes.length, 230);
    assert.equal(got.more, false);
    assert.deepEqual(asked, [null, "dnt_0099", "dnt_0199"]);
  });
  test("an older hub (no `more`) is one page; one that ignores `after` is never read round in circles", async () => {
    let n = 0;
    const older = async () => (n++, { notes: notes(0, 100) });
    assert.equal((await bridge.listAllNotes("del_1", {}, older)).notes.length, 100);
    assert.equal(n, 1);
    n = 0;
    const ignores = async () => (n++, { notes: notes(0, 100), more: true, next_after: "dnt_0099" });
    const got = await bridge.listAllNotes("del_1", {}, ignores);
    assert.equal(got.notes.length, 100);
    assert.ok(n <= 2, `asked ${n} times`);
  });
  test("at most NOTES_PAGES_MOST pages", async () => {
    let n = 0;
    const endless = async (_d, a) => {
      n++;
      const at = a.after ? Number(a.after.slice(4)) + 1 : 0;
      const page = notes(at, 100);
      return { notes: page, more: true, next_after: page.at(-1).id };
    };
    const got = await bridge.listAllNotes("del_1", {}, endless);
    assert.equal(n, bridge.NOTES_PAGES_MOST);
    assert.equal(got.notes.length, 1000);
    assert.equal(got.more, true);
  });
  test("the reader's drafts are read alone too, and a notice's Start reads them all", () => {
    const view = src("deliverables/DeliverableView.tsx");
    assert.match(view, /listAllNotes\(t\.id, threads \? \{ limit: NOTES_WITH_REPLIES_MOST, include_replies: true \} : \{ limit: 100 \}\)/);
    assert.match(view, /listAllNotes\(t\.id, \{ batch_state: "draft", limit: OWN_DRAFTS_MOST \}\)/);
    // A notice's (and an ask's) Start reads through `readStartFacts` (from main).
    assert.match(src("deliverables/readStartFacts.ts"), /listAllNotes\(id, \{ batch_state: "draft", limit: OWN_DRAFTS_MOST \}\)/);
  });
});

describe("R2 one combined wake", () => {
  const me = { kind: "member", member: "mem_1" };
  const draft = { id: "dnt_1", deliverable: "del_1", batch_state: "draft", author: me };
  test("planSendUpdates carries the words as `text`, whole at any length; none when blank", () => {
    const plan = notesModel.planSendUpdates("del_1", [draft], me, "thr_1", null, "  About Sales!B3: keep it  ");
    assert.equal(plan.ok, true);
    assert.deepEqual(plan.args, { deliverable: "del_1", notes: ["dnt_1"], thread: "thr_1", text: "About Sales!B3: keep it" });
    assert.equal("text" in notesModel.planSendUpdates("del_1", [draft], me, "thr_1", null, "   ").args, false);
    const long = Array.from({ length: 1000 }, (_, i) => `Paragraph ${i}: about the intro.`).join("\n\n");
    assert.ok(long.length > 25_000);
    assert.equal(notesModel.planSendUpdates("del_1", [draft], me, "thr_1", null, long).args.text, long, "never dropped for its length");
    assert.equal(notesModel.planSendUpdates("del_1", [], me, "thr_1", null, "words alone").ok, false, "words alone go through the thread");
  });
  test("a hub that refuses `text` takes the batch without it, marked TEXT_UNSENT, and is never sent it again", async () => {
    const state = compat.textState();
    const sent = [];
    const older = async (name, args) => {
      sent.push(args);
      if ("text" in args) throw new Error("invalid command: unknown field `text`, expected one of `deliverable`, `notes`, `thread`, `edits_from`");
      return { deliverable: { op: "batch" } };
    };
    const out = await compat.sendTextAware("deliverable.note_send_batch", { deliverable: "del_1", notes: ["dnt_1"], text: "hi" }, older, state);
    assert.equal(compat.textUnsent(out), true);
    assert.equal(state.takes(), false);
    assert.deepEqual(sent.map((a) => "text" in a), [true, false]);
    const again = await compat.sendTextAware("deliverable.note_send_batch", { deliverable: "del_1", notes: ["dnt_2"], text: "hi" }, older, state);
    assert.equal(compat.textUnsent(again), true);
    assert.deepEqual(sent.map((a) => "text" in a), [true, false, false], "never with it again on this line");
  });
  test("a hub that takes it: one send, not marked; another refusal is the hub's own", async () => {
    const state = compat.textState();
    const out = await compat.sendTextAware("deliverable.note_send_batch", { deliverable: "del_1", text: "hi" }, async () => ({ deliverable: {} }), state);
    assert.equal(compat.textUnsent(out), false);
    assert.equal(state.takes(), true);
    await assert.rejects(compat.sendTextAware("deliverable.note_send_batch", { text: "hi" }, async () => Promise.reject(new Error("no draft notes")), compat.textState()), /no draft notes/);
    assert.equal(compat.unknownTextField("deliverable.note_send_batch", "unknown field `text_x`"), false);
    assert.equal(compat.unknownHoldField("unknown field `text`, expected one of `edits_from`"), null, "a text refusal is never taken for a held-edits one");
  });
  test("the surface sends the words on their own only when the batch did not carry them", () => {
    const surface = src("deliverables/DeliverableSurface.tsx");
    // The replies taken for this send, each by its note's own id (Wave E2: a note still being added has none yet).
    assert.match(surface, /const answers = queued\.replies\.flatMap\(/);
    assert.match(surface, /\bbatch = planSendUpdates\(props\.deliverable\.id, drafts, props\.me, to, edits, words, answers\)/);
    assert.match(surface, /if \(batch\.args\.text && !textUnsent\(out\)\) text = "";/);
    assert.match(surface, /if \(text && props\.onSteer\) await props\.onSteer\(text, about\);/);
    assert.match(src("deliverables/hubBridge.ts"), /const rest = \(n: string, a: unknown\) => sendTextAware\(n, a, \(k, c\) => sendVoiceAware\(k, c, \(m, b\) => sendHoldAware\(m, b, sendDeliverableCommandAsIs, hubHolds\(\)\), hubTakesVoice\(\)\), hubTakesText\(\)\);\s*const out = await sendRepliesAware\(name, args, rest, hubTakesReplies\(\)\);/);
  });
});

describe("R5 Find across a workbook", () => {
  test("workbookOrder starts at the sheet in view and goes round", () => {
    const s = [{ index: 0 }, { index: 2 }, { index: 5 }];
    assert.deepEqual(sheetModel.workbookOrder(s, 2).map((x) => x.index), [2, 5, 0]);
    assert.deepEqual(sheetModel.workbookOrder(s, 0).map((x) => x.index), [0, 2, 5]);
    assert.deepEqual(sheetModel.workbookOrder(s, 9).map((x) => x.index), [0, 2, 5], "a sheet not shown: from the first");
  });
  test("the find line names the match's sheet where there are several", () => {
    assert.equal(sheetModel.findWordsAcross(1, 7, "Sheet2", 3), "2 of 7 · Sheet2");
    assert.equal(sheetModel.findWordsAcross(1, 7, "Sheet1", 1), "2 of 7");
    assert.equal(sheetModel.findWordsAcross(0, 0, "Sheet1", 3), "No matches");
  });
  test("Enter steps on, Shift+Enter back; a match on another sheet opens it first, keeping the matches", () => {
    const ed = src("deliverables/office/SpreadsheetEditor.tsx");
    assert.match(ed, /void runFind\(e\.shiftKey \? -1 : 1\)/);
    // The engine's calls and its progress events (Step 4b): a sheet is searched once its parse says done.
    assert.match(ed, /const engine = \{ call: \(cl\.call as unknown as EngineCall\)\.bind\(cl\), on: \(event: "xlsx:progress", fn: \(data: unknown\) => void\) => cl\.on\(event, fn as never\) \};/);
    assert.match(ed, /findAcrossWorkbook\(engine, untrack\(sheets\), untrack\(active\), q,/);
    // One scan at a time, and only the latest press acts (Review 1 P1-2, M7).
    assert.match(ed, /if \(scanning\?\.key !== key\) \{/);
    assert.match(ed, /const stale = \(\) => gen !== findGen \|\| query\(\)\.trim\(\) !== q \|\| proj\.client\(\) !== cl;/);
    // An incomplete search is never kept as all there is.
    assert.match(ed, /f && f\.complete && f\.query === q && f\.view === latest\.view/);
    // The match is picked on its own sheet even when the sheet's own progress read overtook the load (V-P2a).
    assert.match(ed, /await loadSheet\(m\.sheet\);\s*\} finally \{\s*finding = false;\s*\}\s*if \(stale\(\) \|\| untrack\(active\) !== m\.sheet\) return;\s*\}\s*\/\/[^\n]*\n\s*const at = \{ r0: m\.r, c0: m\.c, r1: m\.r, c1: m\.c \};\s*if \(redrawn\) \{(?:(?!\n    \})[\s\S])*const picked = pick\(at, null\);(?:(?!\n    \})[\s\S])*return picked;\s*\}\s*await pick\(at\);/);
    assert.match(ed, /f\.view === latest\.view/, "an edit (a new draw) finds afresh");
    assert.match(ed, /if \(!finding\) setFound\(null\);/);
    assert.match(ed, /if \(m\.sheet !== active\(\)\) setActiveName\(m\.sheetName\);/);
  });
});

describe("R4 Find inside shadow roots", () => {
  test("textPieces walks open shadow roots and paintFind teaches them the tint", () => {
    const find = src("deliverables/findInFile.ts");
    assert.match(find, /const shadow = \(n as Element\)\.shadowRoot;/);
    assert.match(find, /adoptFindStyles\(shadows\)/);
    assert.match(find, /new WeakSet<ShadowRoot>\(\)/);
    assert.match(find, /\(at\.parentNode as ShadowRoot \| null\)\?\.host/);
    // The tint taught there is the page's own.
    const css = src("deliverables/deliverables.css");
    for (const rule of find.match(/::highlight\([^)]+\)\{[^}]+\}/g)) assert.ok(css.includes(rule), rule);
  });
});

describe("R6 an ask's pinned proposal in Compare", () => {
  test("the proposal is the after side, what it was proposed against the before", () => {
    const pin = src("asks/AskPin.tsx");
    assert.match(pin, /compare: props\.open === "compare" \? compareBefore\(\) : null/);
    assert.match(pin, /rev=\{props\.open === "compare" \? compareAfter\(\) : \(props\.picked \?\? props\.pin\.revision \?\? null\)\}/);
    assert.match(pin, /const compareBefore = \(\) => \(proposed\(\) \? \(props\.pin\.compare_from \?\? props\.head \?\? props\.pin\.head_revision \?\? null\) : \(props\.pin\.revision \?\? null\)\);/);
    assert.match(pin, /const compareAfter = \(\) => \(proposed\(\) \? \(props\.pin\.revision \?\? null\) : \(props\.head \?\? props\.pin\.head_revision \?\? null\)\);/);
  });
  test("the banner offers Review alone where the ask decides", () => {
    const surface = src("deliverables/DeliverableSurface.tsx");
    assert.match(surface, /const askDecides = \(\) => context\(\) === "ask" && !!props\.pinned;/);
    for (const k of ["onDecide", "onKeepMine", "onAskAgain"]) assert.match(surface, new RegExp(`${k}=\\{props\\.sendCommand && !askDecides\\(\\)`));
    assert.match(surface, /onReview=\{offersCompare\(\) && props\.placement !== "compare"/);
  });
});

describe("R7 a file in Files that is a deliverable", () => {
  test("findNodeDeliverable asks by node and path and checks what an older hub answers", async () => {
    world();
    const rows = [
      { id: "del_other", archived: false, source: { kind: "node", node: "nod_1", path: "/w/other.xlsx" } },
      { id: "del_gone", archived: true, source: { kind: "node", node: "nod_1", path: "/w/q3.xlsx" } },
      { id: "del_q3", archived: false, thread: "thr_1", source: { kind: "node", node: "nod_1", path: " /w/q3.xlsx " } },
    ];
    let args;
    globalThis.__dl.read = async (name, a) => ((args = [name, a]), { deliverables: rows, count: 3, more: false });
    const found = await bridge.findNodeDeliverable("nod_1", "/w/q3.xlsx");
    assert.deepEqual(args, ["deliverables.list", { node: "nod_1", path: "/w/q3.xlsx", limit: 10 }]);
    assert.equal(found?.id, "del_q3");
    globalThis.__dl.read = async () => ({ deliverables: [rows[0]], count: 1, more: false });
    assert.equal(await bridge.findNodeDeliverable("nod_1", "/w/q3.xlsx"), null, "another file is never passed off as this one");
  });
  test("the reader opens it as that deliverable, with its thread", () => {
    const files = src("files/Files.tsx");
    assert.match(files, /target=\{match \? \{ kind: "deliverable", id: match\.id \} : \{ kind: "node", node: s\.node, path: s\.path \}\}/);
    assert.match(files, /thread=\{match\?\.thread \?\? undefined\}/);
    assert.match(files, /standalone=\{!match\?\.thread\}/);
    assert.match(files, /onOpenThread=\{match\?\.thread \? \(\) => go\(\{ project: match\.project \?\? null, screen: \{ kind: "thread", id: match\.thread! \} \}\) : undefined\}/);
  });
});

describe("R8 Compare's stepper on the main side", () => {
  test("the change in view drives the main side's selection; the step is kept on a change there is", () => {
    const surface = src("deliverables/DeliverableSurface.tsx");
    assert.match(surface, /activeSelection=\{compareMark\(\) \?\? selection\(\)\}/);
    assert.match(surface, /if \(untrack\(step\) >= n\) setStep\(Math\.max\(0, n - 1\)\);/);
  });
  test("Office, code and data views bring it into view and mark it", () => {
    for (const p of ["deliverables/office/SpreadsheetEditor.tsx", "deliverables/office/DocumentEditor.tsx", "deliverables/office/PresentationEditor.tsx", "deliverables/adapters/CodeAndDocsAdapter.tsx", "deliverables/adapters/DataGridAdapter.tsx"]) assert.match(src(p), /compareTarget\((props|props\.adapter)\)/, p);
    assert.match(src("deliverables/adapters/DataGridAdapter.tsx"), /data-dlv-mark=\{changedAt\(r\(\), c\) \? "" : undefined\}/);
    assert.match(src("deliverables/sharedSurface.css"), /\.dlv \[data-dlv-mark\]\{/);
  });
});

describe("R9 minors", () => {
  test("no thread's line at the foot (#37267): Open thread lives in More on every host", () => {
    const surface = src("deliverables/DeliverableSurface.tsx");
    const view = src("deliverables/DeliverableView.tsx");
    for (const [name, s] of [["DeliverableSurface", surface], ["DeliverableView", view]]) {
      assert.doesNotMatch(s, /dlv-live|threadLine/, name);
    }
    assert.doesNotMatch(surface, /\bonStop\?: \(\) => void|onStop=\{props\.onStop\}/);
    assert.doesNotMatch(view, /stopThread|requestStop|isStopping|threadMark|sendLine/);
    for (const p of ["deliverables/deliverables.css", "deliverables/sharedSurface.css"]) assert.doesNotMatch(src(p), /\.dlv-live/, p);
    // More's Open thread, wired from the surface's own prop.
    assert.match(surface, /onOpenThread\?: \(\) => void;/);
    assert.match(surface, /const offersThread = \(\) => !!props\.onOpenThread && context\(\) !== "thread" && !inNoticeHead\(\);/);
    assert.match(surface, /else if \(value === "thread"\) props\.onOpenThread\?\.\(\);/);
    assert.match(surface, /<Show when=\{offersThread\(\)\}>\s*<MenuItem class="mi" value="thread">\s*Open thread/);
    assert.match(view, /onOpenThread=\{props\.onOpenThread\}/);
    assert.match(src("deliverables/sharedSurface.tsx"), /onOpenThread=\{p\(\)\.onOpenThread\}/);
    // Every host hands it in: Expanded, a pinned Deliverable, Files, a notice.
    assert.match(src("deliverables/DeliverablePage.tsx"), /onOpenThread=\{thread\(\) \? \(\) => go\(\{ project: place\(\)\.project \?\? record\(\)\?\.project \?\? null, screen: \{ kind: "thread", id: thread\(\)! \} \}\) : undefined\}/);
    const pinned = src("views/PinnedDeliverableScreen.tsx");
    assert.match(pinned, /onLoaded=\{\(l\) => setRecord\(l\.deliverable\)\}/);
    assert.match(pinned, /onOpenThread=\{record\(\)\?\.thread \? openThread : undefined\}/);
    assert.match(pinned, /go\(\{ project: r\.project \?\? v\(\)\.project \?\? null, screen: \{ kind: "thread", id: r\.thread \} \}\)/);
    assert.match(pinned, /setRev\(null\);\s*setRecord\(null\);/, "another pinned file never offers the last one's thread");
    // Past its hub's size limit (#57860 P2-B): its size, Download and Unpin, never Try again; any other trouble keeps Try again.
    const [other, large] = pinned.slice(pinned.indexOf("<Show\n              when={tooLargeHere(why)}")).split(/\n {12}>\n/);
    assert.match(other, /title="Deliverable unavailable"[^]*?onClick=\{retry\}/);
    // The file itself is what is said: its name, then its kind and size, with no fault's mark.
    assert.match(large, /icon="i-doc"\s*title=\{readerTrouble\(why, null, file\)\.title\}/);
    assert.match(large, /<Show when=\{file\.name && file\.kind\}>[^\n]*\s*<span>\{bytes\(file\.size\)\}<\/span>/);
    assert.match(large, /aria-disabled=\{file\?\.busy \? "true" : undefined\} onClick=\{\(\) => file\?\.onDownload\?\.\(\)\}>\s*Download/);
    assert.match(large, /onClick=\{\(\) => void unpin\(\)\}>\s*Unpin from sidebar/);
    assert.doesNotMatch(large, /Try again|retry/);
    // `fallback` is called once: `busy` is a getter on the file handed to it, outside the spread that would read it then.
    assert.match(src("deliverables/DeliverableView.tsx"), /get busy\(\) \{\s*return downloading\(\);\s*\},\s*\.\.\.\(troubleDownloads\(why\)/);
    assert.match(src("files/Files.tsx"), /onOpenThread=\{match\?\.thread \?/);
    assert.match(src("asks/NoticeView.tsx"), /onOpenThread=\{fromThread\(\) \?/);
  });
  test("no dead code[data-file] rules; Reply says deliverable", () => {
    assert.doesNotMatch(src("design/app.css"), /code\[data-file\]/);
    const reply = src("md/Reply.tsx");
    assert.match(reply, /"Can't show this deliverable"/);
    assert.match(reply, /"Couldn't open this deliverable"/);
    assert.doesNotMatch(reply, /this page"/);
  });
});

describe("Step 4 fix round (waves/active #31017)", () => {
  /**
   * A fake engine as `@p10node/office-engine@0.22.0` behaves: `xlsx.load` starts a sheet's parse and answers at once;
   * a block read is `complete` once the rows it asks for are in (`done || r1 <= maxRow`), never the whole sheet; the
   * parse ends with `xlsx:progress { sheet, done: true }`, sent at once (before the load's answer) for a sheet already
   * parsed. `parse(sheet)` ends a sheet's parse by hand; `never` keeps sheet 1 parsing.
   */
  function engine({ parsed = [0], never = false } = {}) {
    const calls = [];
    const listeners = new Set();
    const state = new Map([
      [0, { done: parsed.includes(0), maxRow: 2, rows: [{ r: 2, c: 0 }] }],
      [1, { done: parsed.includes(1), maxRow: 0, rows: [{ r: 0, c: 0 }, { r: 4, c: 0 }, { r: 300, c: 1 }] }],
    ]);
    const emit = (data) => [...listeners].forEach((fn) => fn(data));
    const parse = (sheet) => {
      const s = state.get(sheet);
      s.done = true;
      s.maxRow = Math.max(...s.rows.map((m) => m.r));
      emit({ sheet, done: true, rows: s.maxRow + 1 });
    };
    const call = async (method, sheet, ...rest) => {
      calls.push([method, sheet, ...rest]);
      const s = state.get(sheet);
      if (method === "xlsx.load") {
        if (s.done) emit({ sheet, done: true, rows: s.maxRow + 1 });
        else if (sheet === 1 && !never) setTimeout(() => parse(1), 30);
        return undefined;
      }
      if (method === "xlsx.block") return { rows: [], complete: s.done || rest[1] <= s.maxRow };
      // Before its parse is done, only the rows read so far are searched.
      if (method === "xlsx.find") return s.rows.filter((m) => s.done || m.r <= s.maxRow);
      throw new Error(method);
    };
    const on = (event, fn) => {
      assert.equal(event, "xlsx:progress");
      listeners.add(fn);
      return () => listeners.delete(fn);
    };
    return { engine: { call, on }, calls, listeners, state };
  }
  const sheets = [{ index: 0, name: "Summary" }, { index: 1, name: "Detail" }];

  test("Step 4b: a sheet whose first rows are in (a block of row 0 says complete) is still waited for to its done", async () => {
    const e = engine();
    // As Review 2 found: the row-0 block is complete while the sheet still parses.
    assert.equal((await e.engine.call("xlsx.block", 1, 0, 0)).complete, true);
    e.calls.length = 0;
    const got = await sheetModel.findAcrossWorkbook(e.engine, sheets, 0, "levant", { waitMs: 2_000 });
    assert.equal(got.complete, true);
    assert.deepEqual(got.matches.map((m) => `${m.sheetName}!${m.r}:${m.c}`), ["Summary!2:0", "Detail!0:0", "Detail!4:0", "Detail!300:1"], "rows past row 0 found");
    assert.deepEqual(e.calls.map((c) => `${c[0]}:${c[1]}`), ["xlsx.load:0", "xlsx.find:0", "xlsx.load:1", "xlsx.find:1"], "the load asked (the sheet in view too), then found once done");
    assert.equal(e.listeners.size, 0, "every listener let go");
  });

  test("Step 4b: a sheet already parsed answers at once (its done comes before the load's answer)", async () => {
    const e = engine({ parsed: [0, 1] });
    const t0 = Date.now();
    const got = await sheetModel.findAcrossWorkbook(e.engine, sheets, 1, "levant", { waitMs: 5_000 });
    assert.ok(Date.now() - t0 < 1_000);
    assert.equal(got.complete, true);
    assert.equal(got.matches[0].sheetName, "Detail", "from the sheet in view");
    assert.equal(e.listeners.size, 0);
  });

  test("Step 4b: a parse that outlasts its wait is searched as it is, says it is incomplete, and lets go of its listener", async () => {
    const e = engine({ never: true });
    const got = await sheetModel.findAcrossWorkbook(e.engine, sheets, 0, "levant", { waitMs: 60 });
    assert.equal(got.complete, false, "never kept as all there is");
    assert.deepEqual(got.matches.map((m) => `${m.sheetName}!${m.r}`), ["Summary!2", "Detail!0"]);
    assert.equal(e.listeners.size, 0);
  });

  test("Step 4b: a refused load ends the wait at once; the whole workbook is held to totalMs", async () => {
    const e = engine({ never: true });
    const call = e.engine.call;
    e.engine.call = async (method, sheet, ...rest) => (method === "xlsx.load" && sheet === 1 ? Promise.reject(new Error("No sheet #1")) : call(method, sheet, ...rest));
    const t0 = Date.now();
    const got = await sheetModel.findAcrossWorkbook(e.engine, sheets, 0, "x", { waitMs: 5_000 });
    assert.ok(Date.now() - t0 < 1_000, "never waits out a refused load");
    assert.equal(got.complete, false);
    let t = 0;
    const capped = await sheetModel.findAcrossWorkbook(engine({ never: true }).engine, sheets, 0, "x", { waitMs: 5_000, totalMs: 0, now: () => t });
    assert.equal(capped.complete, false, "no room left: not waited for, never complete");
  });

  test("P1-2: a stale search stops between sheets", async () => {
    const e = engine();
    const got = await sheetModel.findAcrossWorkbook(e.engine, sheets, 0, "x", { waitMs: 2_000, stale: () => e.calls.some((c) => c[0] === "xlsx.find") });
    assert.equal(got.complete, false);
    assert.ok(!e.calls.some((c) => c[1] === 1 && c[0] === "xlsx.find"));
    assert.equal(e.listeners.size, 0);
  });

  test("findPlace keeps Find on the match it stood on, stepped, when found again", () => {
    const m = (sheet, r) => ({ sheet, sheetName: String(sheet), r, c: 0 });
    const was = { matches: [m(0, 1), m(1, 0)], at: 1 };
    assert.equal(sheetModel.findPlace(was, [m(0, 1), m(1, 0), m(1, 9)], 1), 2);
    assert.equal(sheetModel.findPlace(was, [m(0, 1), m(1, 0), m(1, 9)], -1), 0);
    assert.equal(sheetModel.findPlace(null, [m(0, 1), m(1, 0)], -1), 1);
    assert.equal(sheetModel.findPlace(was, [], 1), 0);
  });

  test("M5: a text change marks the block its prefix and suffix name; empty words mark none", async () => {
    const [mark] = await loadMany(["deliverables/compareMark"]);
    const blocks = ["The budget for Levant.", "Levant rises in Q4.", "Notes on the Levant line"];
    const id = (b) => b;
    assert.equal(mark.blockFor(blocks, id, { exact: "Levant", prefix: "Notes on the ", suffix: " line" }), blocks[2]);
    assert.equal(mark.blockFor(blocks, id, { exact: "Levant", suffix: " rises" }), blocks[1]);
    assert.equal(mark.blockFor(blocks, id, { exact: "Q4" }), blocks[1]);
    assert.equal(mark.blockFor(blocks, id, { exact: "" }), null);
    assert.equal(mark.blockFor(blocks, id, { exact: "  " }), null);
    assert.equal(mark.selectorKey({ kind: "code", start_line: 1, end_line: 2 }), mark.selectorKey({ kind: "code", start_line: 1, end_line: 2 }));
  });

  test("P2-2, P2-3: marks key on the change by value and are let go of outside Compare", () => {
    const surface = src("deliverables/DeliverableSurface.tsx");
    assert.match(surface, /const compareMark = createMemo\([\s\S]*?\{ equals: \(a, b\) => a === b \|\| JSON\.stringify\(a\) === JSON\.stringify\(b\) \},\s*\);/);
    const code = src("deliverables/adapters/CodeAndDocsAdapter.tsx");
    assert.match(code, /return target\?\.kind === "code" && \(!target\.path \|\| target\.path === props\.path\) \? `\$\{target\.start_line\}:\$\{target\.end_line\}` : null;/);
    assert.match(code, /els = findIn\(host, wanted\.join\(","\)\);/, "M4: one walk for every line");
    const doc = src("deliverables/office/DocumentEditor.tsx");
    assert.match(doc, /return target\?\.kind === "text" \? selectorKey\(target\) : null;/);
    assert.match(src("deliverables/office/SpreadsheetEditor.tsx"), /return target\?\.kind === "cells" && phase\(\) === "ready" \? selectorKey\(target\) : null;/);
    assert.match(src("deliverables/adapters/DataGridAdapter.tsx"), /\}, \{ equals: \(a, b\) => JSON\.stringify\(a\) === JSON\.stringify\(b\) \}\);/);
  });

  test("V-P2c: a phone keeps an ask's Compare", () => {
    assert.match(src("asks/AskPin.tsx"), /phone\(\) \? \(props\.open === "compare" \? "compare" : props\.open === "panel" \? "panel" : "mobile"\) : props\.open/);
  });

  test("P2-1: a Files lookup answered after another file is shown never lays over it", () => {
    const files = src("files/Files.tsx");
    assert.match(files, /if \(!current \|\| fileKey\(current\) !== key\) return;/);
    assert.match(files, /return \(\) => \{\s*settled = true;\s*clearTimeout\(wait\);\s*\};/);
  });

  test("V-P2b: a phone's sheet Find keeps its query (the Steer foot of V-P1 is gone, #38561)", () => {
    const css = src("deliverables/sharedSurface.css");
    assert.doesNotMatch(css, /\.dlv-steer/);
    assert.doesNotMatch(css, /\.dlv-live/);
    assert.match(css, /@container dlv \(max-width:599px\)\{\s*\.dlv \.dlv-sheet-tools \.dlv-sheet-find\{flex:1 1 100%;min-width:0;max-width:none\}\s*\.dlv \.dlv-sheet-find \.dlv-input\{min-width:96px\}/);
  });

  test("M1: a note sink's batch says its words did not go", () => {
    assert.match(src("deliverables/noteSinkBridge.ts"), /\.\.\.\(typeof a\.text === "string" && a\.text\.trim\(\) \? \{ \[TEXT_UNSENT\]: true \} : \{\}\)/);
  });
});
