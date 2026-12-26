// `[Deliverables UX UN-1]` (`#19158`, `itm_01M9ZS4HCZCJN79X82VJ2WVSAM`): one Notes drawer for every kind of file, and
// the member's direct edits returned to the thread with their notes in ONE send. Checked here with no page:
//
//   - unreturned edits: the member's own committed revisions since the newest of someone else's, of the one they last
//     returned or dismissed, and of the file's first; their range and scannable headline;
//   - the tray's tokens and the send's words (`Your edits (rev 4 → 6) · 2 notes`, `Send updates to thread`);
//   - "Send updates to thread" as ONE `note_send_batch` carrying the drafts and `edits_from` (edits alone: `notes: []`);
//     nothing when nothing waits (the replies that ride in it: deliverables-v2-threaded-notes.test.mjs);
//   - the Notes field's target chip and the per-kind hint; a revised file must be the deliverable's own kind;
//   - the picture's press rule (Notes open: a click pins; Space or the middle button pans) and zoom floor (`#19502`);
//   - media's anchor (the playhead, a dragged range) and the returned marker kept per deliverable;
//   - in the source: no adapter draws a Mark, Note on page, In, Out, Note here or Clear button; every save is held
//     (`hold_wake`); the adapters are told `notesOpen`.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import ts from "typescript";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");

const [notes, files, fit, media, returned, compat, sha] = await loadMany([
  "deliverables/notes/notesModel",
  "deliverables/fileTypes",
  "deliverables/adapters/imageFit",
  "deliverables/adapters/mediaAnchor",
  "deliverables/returnedEdits",
  "deliverables/holdCompat",
  "deliverables/sha256Stream",
]);

const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_agent" };
const rev = (seq, actor, over = {}) => ({ id: `rev_${seq}`, deliverable: "del_1", seq, state: "committed", parents: seq > 1 ? [`rev_${seq - 1}`] : [], actor, summary: "Edited in Pill", created_at: seq, byte_size: 10, ...over });
const draft = (id, over = {}) => ({ id, deliverable: "del_1", revision: "rev_1", selector: { kind: "whole" }, body: "b", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, ...over });

describe("held edits as the tray says them (#19158 2.3, P2-7)", () => {
  const held = (over = {}) => ({ from: "rev_4", from_seq: 4, to: "rev_6", to_seq: 6, revisions: ["rev_5", "rev_6"], ...over });
  test("the hub's range, said as tokens", () => {
    assert.deepEqual(notes.heldEditsSummary(held(), []), { fromRevision: "rev_4", fromSeq: 4, toRevision: "rev_6", toSeq: 6, editRevisionIds: ["rev_5", "rev_6"], headline: "Your edits (rev 4 → 6)" });
  });
  test("one save says what changed, or that a revised file was uploaded", () => {
    const one = held({ to: "rev_5", to_seq: 5, revisions: ["rev_5"] });
    assert.equal(notes.heldEditsSummary(one, [rev(5, ME, { change_set_summary: { headline: "3 cells edited", changed_count: 3, conflict_count: 0 } })]).headline, "3 cells edited (rev 4 → 5)");
    assert.equal(notes.heldEditsSummary(one, [rev(5, ME, { summary: notes.UPLOADED_REVISION_SUMMARY })]).headline, "Revised file (rev 4 → 5)");
    assert.equal(notes.heldEditsSummary(one, []).headline, "Your edits (rev 4 → 5)", "not among the revisions read: the plain words");
  });
  test("none from the hub (none held, an older hub), or dismissed up to them or past: nothing offered", () => {
    assert.equal(notes.heldEditsSummary(null, []), null);
    assert.equal(notes.heldEditsSummary(undefined, []), null);
    assert.equal(notes.heldEditsSummary(held({ revisions: [] }), []), null);
    assert.equal(notes.heldEditsSummary(held(), [], { revision: "rev_6", seq: 6 }), null);
    assert.equal(notes.heldEditsSummary(held(), [], { revision: "rev_9", seq: 9 }), null);
    assert.equal(notes.heldEditsSummary(held(), [], { revision: "rev_5", seq: 5 })?.toRevision, "rev_6", "a later save is offered again");
  });
})

describe("the tray's tokens and the one send's words (#19158 2.4)", () => {
  test("edits first, then the notes; tokens, never a sentence", () => {
    const e = { headline: "Your edits (rev 4 → 6)" };
    assert.equal(notes.updatesSummary(e, notes.traySummary(2)), "Your edits (rev 4 → 6) · 2 notes");
    assert.equal(notes.updatesSummary(e, ""), "Your edits (rev 4 → 6)");
    assert.equal(notes.updatesSummary(null, notes.traySummary(2, 0, "edit", 1)), "2 notes, 1 reply");
    assert.equal(notes.updatesSummary(null, ""), "");
    assert.equal(notes.trayLine("2 notes, 1 reply"), "2 notes, 1 reply", "no trailing prose");
  });
  test("Send updates to thread, or Start thread where the file has none", () => {
    assert.equal(notes.sendUpdatesWord(false), "Send updates to thread");
    assert.equal(notes.sendUpdatesWord(true), "Start thread");
  });
});

describe("Send updates to thread is ONE note_send_batch (#19158 2.4)", () => {
  const edits = { fromRevision: "rev_4" };
  test("drafts and edits together, named and to the thread", () => {
    const plan = notes.planSendUpdates("del_1", [draft("dnt_1"), draft("dnt_2")], ME, "thr_agent", edits);
    assert.deepEqual(plan, { ok: true, command: "deliverable.note_send_batch", args: { deliverable: "del_1", notes: ["dnt_1", "dnt_2"], thread: "thr_agent", edits_from: "rev_4" } });
  });
  test("edits alone: an empty list of notes (never all of the member's drafts swept in)", () => {
    assert.deepEqual(notes.planSendUpdates("del_1", [], ME, undefined, edits).args, { deliverable: "del_1", notes: [], edits_from: "rev_4" });
  });
  test("someone else's draft, a sent note or another file's draft never goes; nothing waits: nothing sent", () => {
    const theirs = draft("dnt_x", { author: { kind: "member", member: "mem_2" } });
    const sent = draft("dnt_s", { batch_state: "sent" });
    const other = draft("dnt_o", { deliverable: "del_2" });
    assert.equal(notes.planSendUpdates("del_1", [theirs, sent, other], ME).ok, false);
    assert.deepEqual(notes.planSendUpdates("del_1", [theirs, sent, other], ME, undefined, edits).args.notes, []);
  });
});

describe("the Notes field's target and hint (#19158 1)", () => {
  test("Whole file by default; a moment, a range, any other place", () => {
    assert.equal(notes.anchorWords(null), "Whole file");
    assert.equal(notes.anchorWords({ kind: "whole" }), "Whole file");
    assert.equal(notes.anchorWords({ kind: "time", start_us: 12_400_000 }), "at 0:12");
    assert.equal(notes.anchorWords({ kind: "time", start_us: 12_000_000, end_us: 52_900_000 }), "0:12 – 0:52");
    assert.equal(notes.anchorWords({ kind: "time", start_us: 3_723_000_000 }), "at 1:02:03");
    assert.equal(notes.anchorWords({ kind: "cells", sheet_name: "Sales", range: "b3" }), "Sales!B3");
  });
  test("each kind says how it anchors, in tokens; an unknown kind says nothing", () => {
    for (const k of ["pdf", "image", "video", "audio", "office", "document", "spreadsheet", "presentation", "code", "diff", "data", "model3d", "markdown", "html"]) {
      const h = notes.notesHint(k);
      assert.ok(h.length > 0 && h.length <= 64, `${k}: ${h}`);
      assert.doesNotMatch(h, /\.$/, `${k}: no sentence`);
      assert.doesNotMatch(h, /·/, `${k}: no mid-dot`);
    }
    assert.match(notes.notesHint("pdf"), /Highlight text/);
    assert.match(notes.notesHint("image"), /Click to pin, drag to box/);
    // Under a finger: Tap, and no Space key.
    assert.equal(notes.notesHint("image", true), "Tap to pin, drag to box");
    assert.match(notes.notesHint("pdf", true), /tap a page to pin/);
    for (const k of ["pdf", "image", "video", "model3d", "presentation"]) assert.doesNotMatch(notes.notesHint(k, true), /Click|Space/, k);
    assert.match(notes.notesHint("video"), /drag the timeline/);
    // m3: a finger has no I or O key.
    assert.match(notes.notesHint("video"), /I \/ O/);
    assert.doesNotMatch(notes.notesHint("video", true), /I \/ O/);
    assert.equal(notes.notesHint("nope"), "");
  });
});

describe("a revised file is the deliverable's own kind (#19158 2.2)", () => {
  test("its extension, else its type", () => {
    const pdf = { name: "Q3 board pack.pdf", media_type: "application/pdf" };
    assert.equal(files.revisedFileError(pdf, { name: "Q3 v2.PDF", type: "application/pdf" }), "");
    assert.equal(files.revisedFileError(pdf, { name: "notes.docx", type: "" }), "Choose a .pdf file");
    assert.equal(files.revisedFileError({ name: "export", media_type: "text/csv" }, { name: "export", type: "text/csv" }), "");
    // A name with no extension says the kind its type is saved as (P0 human titles).
    assert.equal(files.revisedFileError({ name: "export", media_type: "text/csv" }, { name: "x", type: "image/png" }), "Choose a .csv file");
    assert.equal(files.revisedFileError({ name: "export", media_type: "application/x-unknown" }, { name: "x", type: "image/png" }), "Choose a file of the same type");
  });
  test("m5: an extension that names the same kind is the same kind", () => {
    for (const [want, got] of [["a.jpg", "b.JPEG"], ["a.jpeg", "b.jpg"], ["a.tif", "b.tiff"], ["a.html", "b.htm"], ["a.md", "b.markdown"]]) {
      assert.equal(files.revisedFileError({ name: want, media_type: "" }, { name: got, type: "" }), "", `${want} ← ${got}`);
    }
    assert.equal(files.revisedFileError({ name: "a.jpg", media_type: "" }, { name: "b.png", type: "" }), "Choose a .jpg file");
    // A title written for people: the kind its file or its type says (P0 human titles).
    const plan = { name: "Q1 Operating Plan (XLSX)", media_type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", source: { kind: "node", node: "nod_1", path: "/w/q1_operating_plan.xlsx" } };
    assert.equal(files.revisedFileError(plan, { name: "Q1 plan v2.xlsx", type: "" }), "");
    assert.equal(files.revisedFileError(plan, { name: "notes.docx", type: "" }), "Choose a .xlsx file");
    assert.equal(files.revisedFileError({ name: "Launch Brief (DOCX)", media_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document" }, { name: "brief.docx", type: "" }), "");
  });
  test("P2-6: past the size a revised file may be, said at once", () => {
    assert.equal(files.revisedFileTooLarge(files.REVISED_FILE_MOST), "");
    assert.match(files.revisedFileTooLarge(files.REVISED_FILE_MOST + 1), /^This file is 4\.0 GB: a revised file is at most 4\.0 GB$/);
    assert.match(files.revisedFileTooLarge(12 * 1024 ** 3), /^This file is 12 GB/);
  });
});

describe("the picture annotates only while Notes is open (#19158 1, #19502)", () => {
  test("a press marks: the main button, Notes open, Space not held", () => {
    assert.equal(fit.marksOnPress(true, 0, false), true);
    assert.equal(fit.marksOnPress(true, 0, true), false, "Space-drag pans");
    assert.equal(fit.marksOnPress(true, 1, false), false, "the middle button pans");
    assert.equal(fit.marksOnPress(false, 0, false), false, "reading: a drag pans");
  });
  test("zooming out below ZOOM_MIN never steps up to it", () => {
    const near = (a, b, msg) => assert.ok(Math.abs(a - b) < 1e-9, `${msg}: ${a} ≈ ${b}`);
    assert.equal(fit.zoomStep(0.02, 0.8, 0.5), 0.02, "stays where it is, never up to 0.05");
    near(fit.zoomStep(0.04, 0.8, 0.02), 0.032, "a fit below it: down to the step");
    near(fit.zoomStep(0.2, 0.8, 0.5), 0.16, "above ZOOM_MIN: the step");
  });
});

describe("media's anchor (#19158 1)", () => {
  test("a drag on the timeline marks an ordered range; a press is a moment", () => {
    assert.deepEqual(media.rangeFromDrag(100, 300, 1000, 60), [6, 18]);
    assert.deepEqual(media.rangeFromDrag(300, 100, 1000, 60), [6, 18], "dragged back: still ordered");
    assert.equal(media.rangeFromDrag(100, 104, 1000, 60), null, "under RANGE_DRAG_PX: a seek");
    assert.equal(media.rangeFromDrag(100, 300, 0, 60), null, "no timeline yet");
    assert.equal(media.rangeFromDrag(100, 300, 1000, 0), null, "no length yet");
  });
  test("the playhead's moment: the whole second while it plays, exact once it stops", () => {
    assert.equal(media.anchorMoment(12.73, true), 12);
    assert.equal(media.anchorMoment(12.73, false), 12.73);
    assert.equal(media.anchorMoment(-1, false), 0);
    assert.equal(media.anchorMoment(Number.NaN, true), 0);
  });
});

describe("the member's own dismissal, per deliverable (#19158 2.3, m2)", () => {
  test("marked with its number, read back, moved on; another file keeps its own", () => {
    assert.equal(returned.returnedRevision("del_r"), null);
    returned.markEditsReturned("del_r", "rev_6", 6);
    returned.markEditsReturned("del_s", "rev_2", 2);
    assert.deepEqual(returned.returnedRevision("del_r"), { revision: "rev_6", seq: 6 });
    returned.markEditsReturned("del_r", "rev_9", 9);
    assert.deepEqual(returned.returnedRevision("del_r"), { revision: "rev_9", seq: 9 });
    assert.deepEqual(returned.returnedRevision("del_s"), { revision: "rev_2", seq: 2 });
  });
  test("only revision ids and numbers, under a key of its own; other tabs follow it", () => {
    const src = read("deliverables/returnedEdits.ts");
    assert.match(src, /const KEY = "pill\.dlv\.returned";/);
    assert.doesNotMatch(src, /pill\.hub/);
    assert.match(src, /window\.addEventListener\("storage", \(e: StorageEvent\) => \{\s*if \(e\.key === KEY \|\| e\.key === null\) setMarks\(\(all\) => fresh\(all, e\.newValue\)\);/);
  });
});

describe("a hub that predates held edits (#19158 P1-2)", () => {
  const refuse = (field) => Object.assign(new Error(`invalid command: unknown field \`${field}\`, expected one of \`deliverable\`, \`notes\``), {});
  test("an unknown-field refusal is told apart; the fields are taken off; edits alone are nothing to send", () => {
    assert.equal(compat.unknownHoldField("unknown field `hold_wake`, expected one of ..."), "hold_wake");
    assert.equal(compat.unknownHoldField("unknown field `edits_from`"), "edits_from");
    assert.equal(compat.unknownHoldField("the head is rev_1"), null);
    assert.deepEqual(compat.withoutHoldFields("deliverable.commit_revision", { a: 1, hold_wake: true }), { a: 1 });
    assert.deepEqual(compat.withoutHoldFields("deliverable.note_send_batch", { notes: ["n"], edits_from: "r" }), { notes: ["n"] });
    assert.equal(compat.withoutHoldFields("deliverable.note_send_batch", { notes: [], edits_from: "r" }), null);
    assert.deepEqual(compat.withoutHoldFields("deliverable.answer_review", { ask: "a", return_edits: true }), { ask: "a" });
  });
  test("an older hub: refused once, sent again without, and never sent the fields again", async () => {
    const state = compat.holdState();
    const sent = [];
    const old = async (name, args) => {
      sent.push(args);
      for (const f of compat.HOLD_FIELDS) if (f in args) throw refuse(f);
      return { ok: name };
    };
    assert.deepEqual(await compat.sendHoldAware("deliverable.commit_revision", { a: 1, hold_wake: true }, old, state), { ok: "deliverable.commit_revision" });
    assert.deepEqual(sent, [{ a: 1, hold_wake: true }, { a: 1 }]);
    assert.equal(state.holds(), false);
    await compat.sendHoldAware("deliverable.commit_revision", { a: 2, hold_wake: true }, old, state);
    assert.deepEqual(sent.at(-1), { a: 2 }, "not tried again");
    assert.equal(sent.length, 3);
    assert.equal(await compat.sendHoldAware("deliverable.note_send_batch", { notes: [], edits_from: "r" }, old, state), null, "edits alone: nothing sent (that hub woke per save)");
    assert.equal(sent.length, 3);
  });
  test("a UN-1 hub: sent as it is, known to hold; any other refusal is the hub's own", async () => {
    const state = compat.holdState();
    const ok = async () => "done";
    assert.equal(await compat.sendHoldAware("deliverable.commit_revision", { hold_wake: true }, ok, state), "done");
    assert.equal(state.holds(), true);
    const conflict = async () => {
      throw new Error("the head is rev_2, not rev_1");
    };
    await assert.rejects(compat.sendHoldAware("deliverable.commit_revision", { hold_wake: true }, conflict, compat.holdState()), /the head is rev_2/);
  });
});

describe("a large file's SHA-256, a slice at a time (#19158 P2-6)", () => {
  const hex = (s) => new sha.Sha256().update(new TextEncoder().encode(s)).hex();
  test("the standard's own vectors", () => {
    assert.equal(hex(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert.equal(hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert.equal(hex("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
  });
  test("fed in pieces of every size, the same digest", () => {
    const bytes = new Uint8Array(1000).map((_, i) => (i * 31 + 7) & 255);
    const whole = new sha.Sha256().update(bytes).hex();
    for (const step of [1, 3, 63, 64, 65, 333]) {
      const h = new sha.Sha256();
      for (let i = 0; i < bytes.length; i += step) h.update(bytes.subarray(i, i + step));
      assert.equal(h.hex(), whole, `pieces of ${step}`);
    }
  });
  test("a file past WHOLE_HASH_MOST is read in slices, never whole", async () => {
    const reads = [];
    const size = sha.WHOLE_HASH_MOST + 3 * sha.SLICE_BYTES + 5;
    const fake = {
      size,
      slice(a, b) {
        return { arrayBuffer: async () => (reads.push(b - a), new Uint8Array(b - a).buffer) };
      },
      arrayBuffer: async () => assert.fail("never read whole"),
    };
    const seen = [];
    const out = await sha.sha256OfBlob(fake, (d) => seen.push(d));
    assert.match(out, /^[0-9a-f]{64}$/);
    assert.ok(reads.every((n) => n <= sha.SLICE_BYTES), "no read past a slice");
    assert.equal(reads.reduce((a, b) => a + b, 0), size);
    assert.equal(seen.at(-1), 1);
  });
});

describe("in the source (#19158)", () => {
  const code = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
  const adapterFiles = [
    ...readdirSync(resolve(SRC, "deliverables/adapters")).filter((f) => f.endsWith(".tsx")).map((f) => `deliverables/adapters/${f}`),
    ...readdirSync(resolve(SRC, "deliverables/office")).filter((f) => f.endsWith(".tsx")).map((f) => `deliverables/office/${f}`),
  ];
  test("no adapter draws a Mark, Note on page, In, Out, Note here or Clear button", () => {
    for (const f of adapterFiles) {
      const c = code(read(f));
      for (const gone of ['label="Mark"', '"Note on page"', 'label="In"', 'label="Out"', 'label="Note here"', 'label="Clear"', '"Note range"', "`Note at "]) {
        assert.ok(!c.includes(gone), `${f}: ${gone}`);
      }
    }
  });
  test("the surface tells the adapter Notes is open (never in a card or Compare, never where no note can be written), and the other side never", () => {
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    // Drawn (`notesShown`: never in a card or Compare) and writable (`notesCanWrite`: never on a read-only surface).
    assert.match(s, /const annotating = \(\) => notesShown\(\) && notesCanWrite\(\);/);
    assert.match(s, /const notesShown = \(\) => notesOpen\(\) && offersNotes\(\) && props\.placement !== "inline" && props\.placement !== "compare";/);
    assert.match(s, /const anchoredAway = \(\) => [^;]*notesCanWrite\(\)[^;]*;/, "m4");
    // While comparing, the stepper's change is the main side's selection (DL-2C follow-up R8).
    assert.match(s, /activeSelection=\{compareMark\(\) \?\? selection\(\)\}\s*notesOpen=\{annotating\(\)\}/);
    assert.match(s, /activeSelection=\{compareMark\(\)\?\.kind === "cells" \? compareMark\(\) : null\}\s*notesOpen=\{false\}/);
    for (const f of ["deliverables/adapters/ImageAdapter.tsx", "deliverables/adapters/MediaAdapter.tsx"]) {
      assert.match(code(read(f)), /const annotating = \(\) => !!props\.notesOpen && !props\.readOnly && props\.placement !== "inline";/, f);
    }
    // A PDF being edited is not annotated (#26931).
    assert.match(code(read("deliverables/adapters/PdfAdapter.tsx")), /const annotating = \(\) => !!props\.notesOpen && !props\.readOnly && props\.placement !== "inline" && !edit\.active\(\);/);
  });
  test("the one send saves what is staged first (refusing with the file's words), then sends ONE batch with the edits", () => {
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /if \(send\) \{\s*const unsaved = await flushEdits\(\);\s*if \(unsaved\) \{\s*const more = [^;]*;\s*if \(!more\) throw new Error\(unsaved\);\s*keepEdits = true;\s*\}\s*\}\s*if \(!send && !text\.trim\(\) && !starting\) throw/, "P1-1: saved before any thread is started; #22245 n3: an unsaved save keeps only the edits back");
    assert.match(s, /const edits = keepEdits \? null : \(untrack\(offeredEdits\) \?\? null\);/, "n3");
    // P2-1: Start thread is told too, and the file's own brief leaves the held edits out.
    assert.match(s, /const made = await props\.onStartThread\(text, about, \{ withEdits: !keepEdits \}\);/);
    assert.match(code(read("deliverables/DeliverableView.tsx")), /edits: t\.kind === "deliverable" && opts\?\.withEdits !== false \? untrack\(edits\) : null,/);
    // The words typed go in the same batch (DL-2C follow-up R2): ONE message, ONE wake.
    // Wave E2: what would go is drawn as sent at once (`sendable`), then the batch goes by the hub's names for the drafts.
    assert.match(s, /const sendable = planSendUpdates\(props\.deliverable\.id, waiting, props\.me, to, edits, words, queued\.replies\);\s*if \(sendable\.ok\) \{/);
    // Its replies let go in a `finally` (#36396 m-B): only the hub taking the batch sends them.
    assert.match(s, /batch = planSendUpdates\(props\.deliverable\.id, drafts, props\.me, to, edits, words, answers\);\s*if \(batch\.ok\) \{\s*out = [^;]*await send\(batch\.command as DeliverableCommandName, batch\.args\)[^;]*;\s*taken = true;/);
    assert.match(s, /taken = true;\s*\} else if \(stay\.size\) \{\s*throw new Error\(NOTE_UNNAMED\);\s*\}\s*\}\s*\} finally \{\s*queued\.done\(taken\);\s*if \(!taken\) rollback\(\);\s*\}/);
    assert.match(s, /flushEdits: \(step: \(\) => Promise<string \| null>\) => \{\s*flushers\.add\(step\);/);
    assert.match(code(read("deliverables/office/OfficeView.tsx")), /host\?\.flushEdits\?\.\(async \(\) => \{\s*if \(!live\) return null;\s*if \(inConflict\) return SESSION_WORDS\.conflict;\s*if \(await flushNow\(\)\.catch\(\(\) => false\)\) return null;/);
    assert.equal((s.match(/note_send_batch|planSendBatch\(/g) ?? []).length, 0, "the surface never sends a second batch of its own");
  });
  test("every save is held for the send (hold_wake); an upload carries its own summary", () => {
    const b = code(read("deliverables/hubBridge.ts"));
    assert.match(b, /summary: info\.summary\?\.trim\(\) \|\| "Edited in Pill",\s*\.\.\.\(hold \? \{ hold_wake: true \} : \{\}\),/);
    // Hashed a slice at a time, and once a save: the editor's own hash (`info.sha256`) is taken as it is (#28914 R2-3).
    assert.match(b, /const sha256 = info\.sha256 \?\? \(await sha256OfBlob\(bytes, /, "P2-6: hashed a slice at a time");
    assert.match(b, /const rest = \(n: string, a: unknown\) => sendTextAware\(n, a, \(k, c\) => sendVoiceAware\(k, c, \(m, b\) => sendHoldAware\(m, b, sendDeliverableCommandAsIs, hubHolds\(\)\), hubTakesVoice\(\)\), hubTakesText\(\)\);\s*const out = await sendRepliesAware\(name, args, rest, hubTakesReplies\(\)\);/, "P1-2");
    const v = code(read("deliverables/DeliverableView.tsx"));
    assert.match(v, /summary: UPLOADED_REVISION_SUMMARY/);
    assert.match(v, /onUploadRevision=\{sink\(\) && !isProvider\(\)(?: && !isRelease\(\))? \? uploadRevision : undefined\}/, "m6 (a release, NI-P2, is published again too)");
    assert.match(v, /deliverableSaveSink\(record\(\)!\.id, \{ hold: props\.context !== "notice" \|\| !!thread\(\) \}\)/, "P2-1: no hold where there is no send");
    // A notice a thread posted sends back to it: the host's thread stands in where the record names none.
    assert.match(v, /return record\(\)\?\.thread \?\? own \?\? props\.thread \?\? undefined;/);
  });
  test("More offers Upload revised file where the file can take a revision", () => {
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(s, /const offersUpload = \(\) => !!props\.onUploadRevision(?: && !release\(\))? && !readOnly\(\) && props\.placement !== "inline" && props\.placement !== "compare" && !props\.deliverable\.archived;/);
    assert.match(s, /<MenuItem class="mi" value="upload">\s*Upload revised file\s*<\/MenuItem>/);
  });
  test("an ask's answer returns the held edits whatever its verdict; a notice's Start thread carries them", () => {
    // `#22245` n1: only while edits are offered here (none dismissed on this device), never unasked.
    const a = code(read("asks/AskPin.tsx"));
    // The replies that wait ride in the same review (#36396): an answer with only replies still goes.
    assert.match(a, /const held = !unsaved && pins\(\)\.some\(\(p\) => !!files\.get\(p\.deliverable\)\?\.edits\);\s*const carries = !!plan \|\| held \|\| allReplies\.length > 0;[\s\S]*?\s*if \(carries\) \{\s*await sendDeliverableCommand\("deliverable\.answer_review", \{ ask: props\.ask, \.\.\.\(plan \?\? \{ attached_note_ids: \[\] \}\), \.\.\.\(held \? \{ return_edits: true \} : \{\}\), \.\.\.\(allReplies\.length \? \{ replies: allReplies \} : \{\}\) \}\);\s*\}\s*answered = true;/);
    assert.doesNotMatch(a, /return_edits: true \}\);/);
    // `#25563` r3: the notice's foot Start thread reads the file's save state at once (never awaiting a flush) and
    // leaves the held edits out unless clean, on both the loaded and the read-for-Start paths (`openBrief`).
    const n = code(read("asks/NoticeView.tsx"));
    assert.match(n, /const openBrief = \(id: string, l: StartCarried \| null\) => \{\s*const unsaved = saves\.get\(id\)\?\.\(\) \?\? null;/);
    assert.match(n, /edits: unsaved \? null : \(l\?\.edits \?\? null\),/);
    // Each file's save state, by deliverable, from its newest mount (`newest`), gone with its surface.
    assert.match(n, /saveCheck=\{\(c\) => void \(c \? saves\.set\(id, c\) : saves\.delete\(id\)\)\}/);
    assert.match(n, /const saveOf = newest<DeliverableSaveCheck>\(\(c\) => \{\s*save = c;\s*props\.saveCheck\(c\);\s*\}\);/);
    assert.match(code(read("deliverables/DeliverableView.tsx")), /saveCheck=\{props\.saveCheck\}/);
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    // Handed as the same synchronous, non-flushing read, with `settle` (the flush, bounded whole) beside it.
    assert.match(s, /props\.saveCheck\?\.\(Object\.assign\(unsavedNow, \{ settle: settleSaves, savedVersion \}\)\);\s*onCleanup\(\(\) => props\.saveCheck\?\.\(null\)\);/);
    // The settle's whole wait is bounded, the flush's own steps too (an upload that waits on a dropped line): it answers
    // "still saving" at the bound, its timer always cleared. Send updates to thread still calls `flushEdits` itself.
    const settle = s.slice(s.indexOf("const settleSaves = async"), s.indexOf("const savedVersion = ()"));
    assert.match(settle, /setTimeout\(\(\) => done\(LATE\), SETTLE_SAVES_MS\)/);
    assert.match(settle, /const why = await Promise\.race\(\[flushEdits\(\), late\]\);\s*return why === LATE \? \(unsavedNow\(\) \?\? UNSAVED_WORDS\.saving\) : why;/);
    assert.match(settle, /finally \{\s*clearTimeout\(timer\);\s*\}/);
    assert.match(s, /const unsaved = await flushEdits\(\);/, "the send's own flush is unchanged");
    assert.match(s, /export const SETTLE_SAVES_MS = 8_000;/);
    assert.match(read("asks/askPin.ts"), /export const SETTLE_PINS_MS = 8_000;/, "the ask's bound is the surface's");
    assert.match(s, /const savedVersion = \(\): string \| null \| undefined => \{\s*const s = untrack\(save\);\s*return s\?\.state === "saved" \? \(s\.detail\?\.version \?\? null\) : undefined;\s*\};/);
    assert.match(s, /const unsavedNow = \(\): string \| null => \{\s*const st = untrack\(saveState\);/, "the read itself awaits and saves nothing");
    assert.match(s, /export type DeliverableSaveCheck = \(\(\) => string \| null\) & \{\s*settle\?: \(\) => Promise<string \| null>;\s*savedVersion\?: \(\) => string \| null \| undefined;\s*\};/);
    assert.match(s, /while \(Date\.now\(\) < until && untrack\(saveState\) === "saving"\)[^\n]*\n\s*return unsavedNow\(\);/, "the send's own words, the same check");
    assert.match(code(read("deliverables/carry.ts")), /edits_from: carry\.editsFrom/);
  });
  test("#25660 P2-1: the pinned files' save state an answer reads (`pinsUnsaved`)", async () => {
    const P = await load("asks/askPin");
    assert.equal(P.pinsUnsaved([]), null, "no file mounted: nothing holds the edits back");
    assert.equal(P.pinsUnsaved([null, undefined, () => null]), null, "every one saved");
    assert.equal(P.pinsUnsaved([() => null, () => "Still saving…", () => "In conflict"]), "Still saving…", "the first file's words not saved");
    let reads = 0;
    P.pinsUnsaved([() => (reads++, "Unsaved"), () => (reads++, null)]);
    assert.equal(reads, 1, "read at once, and no further than the first not saved");
  });
  test("settlePins: every pinned file's save is let land at once; the first file's words still not saved, else null", async () => {
    const P = await load("asks/askPin");
    assert.equal(await P.settlePins([]), null, "no file mounted");
    assert.equal(await P.settlePins([null, undefined]), null, "none mounted");
    // Clean: each settle runs, null.
    let settles = 0;
    const clean = Object.assign(() => null, { settle: async () => (settles++, null) });
    assert.equal(await P.settlePins([clean, clean]), null);
    assert.equal(settles, 2);
    // A save under way that lands: its read said "Saving…" at the press, its settle says null once it landed.
    let landed = false;
    const saving = Object.assign(() => (landed ? null : "Saving…"), { settle: () => new Promise((done) => setTimeout(() => ((landed = true), done(null)), 20)) });
    assert.equal(saving(), "Saving…");
    assert.equal(await P.settlePins([saving]), null, "settled: the edits may go");
    // One that fails, refuses or throws: its words.
    assert.equal(await P.settlePins([Object.assign(() => null, { settle: async () => "In conflict" })]), "In conflict");
    assert.equal(await P.settlePins([Object.assign(() => null, { settle: async () => { throw new Error("The save was refused"); } })]), "The save was refused");
    assert.equal(await P.settlePins([Object.assign(() => null, { settle: () => { throw new Error("thrown at once"); } })]), "thrown at once");
    assert.equal(await P.settlePins([Object.assign(() => null, { settle: async () => { throw new Error(""); } })]), "The file could not be saved", "never an empty word taken as saved");
    // A check with no settle (an older surface): read as it is.
    assert.equal(await P.settlePins([() => "Unsaved changes"]), "Unsaved changes");
    assert.equal(await P.settlePins([() => null]), null);
    assert.equal(await P.settlePins([() => { throw new Error("read threw"); }]), "read threw");
    // Several at once, in parallel; the first file's words in pin order, whichever settles first.
    const order = [];
    const slow = Object.assign(() => "Saving…", { settle: () => new Promise((done) => setTimeout(() => (order.push("slow"), done("Still saving")), 30)) });
    const fast = Object.assign(() => null, { settle: () => new Promise((done) => setTimeout(() => (order.push("fast"), done("In conflict")), 5)) });
    const started = Date.now();
    assert.equal(await P.settlePins([slow, fast, clean]), "Still saving", "the first pinned file's words");
    assert.deepEqual(order, ["fast", "slow"], "both ran together");
    assert.ok(Date.now() - started < 200, "never one after another");
    // 1 of 2 dirty: held back.
    assert.equal(await P.settlePins([clean, Object.assign(() => "Unsaved changes", { settle: async () => "Unsaved changes" })]), "Unsaved changes");
  });
  test("settlePins: never longer than its bound, whatever a settle waits on; a file not settled by then holds the edits back", async () => {
    const P = await load("asks/askPin");
    assert.equal(P.SETTLE_PINS_MS, 8_000);
    const hung = Object.assign(() => "Saving…", { settle: () => new Promise(() => {}) });
    let started = Date.now();
    assert.equal(await P.settlePins([hung], 50), "Saving…", "its own words as it reads now");
    assert.ok(Date.now() - started < 1_000, "back at the bound");
    // A file that reads clean while its settle still hangs: still saving, never taken as saved.
    started = Date.now();
    assert.equal(await P.settlePins([Object.assign(() => null, { settle: () => new Promise(() => {}) })], 50), "Your edits are still saving. Send again in a moment.");
    assert.ok(Date.now() - started < 1_000);
    // One settled in time keeps its answer; the first in pin order wins.
    const clean = Object.assign(() => null, { settle: async () => null });
    assert.equal(await P.settlePins([clean, hung], 50), "Saving…");
    assert.equal(await P.settlePins([clean, clean], 50), null, "all settled in time: no wait for the bound");
    // A read that throws at the bound says why.
    assert.equal(await P.settlePins([Object.assign(() => { throw new Error("gone"); }, { settle: () => new Promise(() => {}) })], 20), "gone");
    // The timer is cleared once all settled: a run with the default bound ends at once (the test would hold for 8 s).
    started = Date.now();
    assert.equal(await P.settlePins([clean]), null);
    assert.ok(Date.now() - started < 1_000);
  });
  test("an ask's answer lets every pinned file's save land first, and returns held edits only when all are saved", () => {
    const a = code(read("asks/AskPin.tsx"));
    const carry = a.slice(a.indexOf("const carry = async (verdict:"), a.indexOf("createEffect(", a.indexOf("const carry = async (verdict:")));
    const at = carry.indexOf("const settled = await settlePins(");
    assert.ok(at > 0, "the carry settles the pinned files' saves");
    // Inside the try, first: a throw is the carry's refusal (a toast, false), never an ask left busy. One budget for the
    // settle and the wait for the new heads; what was not saved and the heads shown are read just before.
    const opens = carry.indexOf("try {");
    assert.ok(opens > 0 && opens < at, "inside the try");
    assert.match(
      carry.slice(opens),
      /^try \{\s*const deadline = Date\.now\(\) \+ SETTLE_PINS_MS;\s*const ids = pins\(\)\.map\(\(p\) => p\.deliverable\);\s*const before = new Map\(ids\.map\(\(id\) => \[id, loaded\(\)\.get\(id\)\?\.head\?\.id \?\? null\] as const\)\);\s*const dirty = ids\.filter\(\(id\) => !!saves\.get\(id\)\?\.\(\)\);\s*const settled = await settlePins\(\s*ids\.map\(\(id\) => saves\.get\(id\)\),\s*Math\.max\(0, deadline - Date\.now\(\)\),?\s*\);/,
    );
    // Then the files whose save it landed tell their new head, within what is left, before the yes is checked.
    const heads = carry.indexOf("await Promise.all(dirty.filter((id) => awaitsHead(id, before.get(id) ?? null)).map((id) => newHead(id, before.get(id) ?? null, deadline - Date.now())));");
    assert.ok(heads > at, "the new heads after the settle");
    assert.ok(heads < carry.indexOf("await confirmYes()"), "both before the yes is checked");
    // The replies ride in the review (#36396): read after the settle, with the plan.
    assert.ok(at < carry.indexOf("takeBatchReplies(") && at < carry.indexOf("carryPlan("), "before the replies and the plan");
    // Read again, at once, just before the held edits are asked for: an edit made while the answer waited holds them.
    const recheck = carry.indexOf("const unsaved = settled ?? pinsUnsaved(pins().map((p) => saves.get(p.deliverable)));");
    assert.ok(recheck > carry.indexOf("carryPlan("), "after every wait");
    assert.match(carry.slice(recheck), /^const unsaved = settled \?\? pinsUnsaved\([^;]*\);\s*const held = !unsaved && /);
    assert.doesNotMatch(carry.slice(recheck, carry.indexOf("const held")), /\bawait\b/);
    // A wait for a new head ends when the file's view tells one, at its bound, or when the ask goes: never left behind.
    assert.match(a, /for \(const w of \[\.\.\.headWaits\]\) if \(w\.id === id && w\.before !== head\) w\.done\(\);/);
    assert.match(a, /onCleanup\(\(\) => \{\s*for \(const w of \[\.\.\.headWaits\]\) w\.done\(\);\s*\}\);/);
    assert.match(a, /done: \(\) => \{\s*clearTimeout\(timer\);\s*headWaits\.delete\(w\);\s*resolve\(\);\s*\}/);
    // Each pinned file's surface hands its save state to the ask, by deliverable; gone with its surface.
    assert.match(a, /const saves = new Map<string, DeliverableSaveCheck>\(\);/);
    assert.match(a, /onSaveCheck=\{\(c\) => void \(c \? saves\.set\(id, c\) : saves\.delete\(id\)\)\}/);
    assert.match(a, /const saveCheck = saveCheckOf\(\);\s*const closeCheck = closeCheckOf\(\);\s*return \(\s*<DeliverableView/);
    assert.match(a, /closeCheck=\{closeCheck\}\s*saveCheck=\{saveCheck\}/);
    // The ask's screen runs the carry with nothing awaited before it, on both of its answers (one verdict; the bar's).
    const v = read("asks/AskView.tsx");
    const submit = v.slice(v.indexOf("const submit = async (e: MouseEvent"), v.indexOf("// One question: its answer, as its own button sends it."));
    const verdictAt = submit.indexOf("// One question, answered by its verdict.");
    const one = submit.indexOf("await carried(verdict");
    const many = submit.indexOf("await carried(sending");
    const missingAt = submit.indexOf("const missing = list.flatMap");
    assert.ok(verdictAt > 0 && one > verdictAt && missingAt > one && many > missingAt);
    // The only wait before either is for the ask's page notes still on their way (`notesLanded`), before the answer
    // is ready; from there on, nothing is awaited before the carry reads the save state.
    assert.ok(submit.indexOf("await notesLanded(pages)") < verdictAt, "the page notes' wait comes first");
    assert.doesNotMatch(code(submit.slice(verdictAt, one)), /\bawait\b/);
    assert.doesNotMatch(code(submit.slice(missingAt, many)), /\bawait\b/);
  });
  test("#25660 P2-1: a pinned file remounted (Back, a move) hands on the newest mount's save state; an older mount going after it clears nothing", () => {
    const a = code(read("asks/AskPin.tsx"));
    const body = a.slice(a.indexOf("const saveCheckOf = () => {"), a.indexOf("const back = () =>", a.indexOf("const saveCheckOf = () => {")));
    const out = [];
    const js = ts.transpileModule(`let save = null; ${body} return saveCheckOf;`, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
    // eslint-disable-next-line no-new-func
    const make = new Function("props", js)({ onSaveCheck: (c) => out.push(c) });
    const one = make();
    const two = make();
    const f1 = () => "Unsaved changes";
    const f2 = () => null;
    one(f1);
    two(f2);
    one(null);
    assert.deepEqual(out, [f1, f2], "the older mount's cleanup after the newer one's set clears nothing");
    two(null);
    assert.deepEqual(out, [f1, f2, null], "the newest mount gone: cleared");
    two(null);
    assert.equal(out.length, 3, "cleared once");
  });
  test("Review 1 Minor 3: AskPin's dismissed-run words match held_edits (a newer save re-offers only when it extends the same run)", () => {
    const raw = read("asks/AskPin.tsx");
    assert.match(raw, /A dismissed run comes back\s*\/\/ whole once a newer save lands, when it extends the same run \(another's commit in between ends it, `held_edits`\)\./);
  });
  test("pins and selections on a zoomed stage are counter-scaled by --dla-zoom (#19441)", () => {
    const css = read("deliverables/adapters/adapters.css");
    assert.match(css, /\.dla-stage \.dla-pin-n\{transform-origin:0 0;transform:scale\(calc\(1 \/ var\(--dla-zoom,1\)\)\) translate\(-50%,-50%\)\}/);
    assert.match(code(read("deliverables/adapters/ImageAdapter.tsx")), /"--dla-zoom": String\(zoom\(\)\)/);
  });
});

const [pins, facts] = await loadMany(["asks/askPin", "deliverables/startFacts"]);

describe("a held autosave the hub squashed into its slot (a new id at the same seq)", () => {
  /** A revision id as the hub mints them (a ULID): one minted later sorts after. */
  const minted = (t) => `rev_${t.padEnd(26, "0")}`;
  const R1 = minted("01MAD6");
  const OLD = minted("01MAD7");
  const NEW = minted("01MAD8");
  const NEWER = minted("01MAD9");

  test("held edits: a dismissal of the replaced save offers the newer one again; the newer one's own, or a higher number, hides it", () => {
    const held = { from: R1, from_seq: 1, to: NEW, to_seq: 2, revisions: [NEW] };
    assert.equal(notes.heldEditsSummary(held, [], { revision: OLD, seq: 2 })?.toRevision, NEW, "same number, another id: a later save");
    assert.equal(notes.heldEditsSummary(held, [], { revision: NEW, seq: 2 }), null);
    assert.equal(notes.heldEditsSummary(held, [], { revision: minted("01MADA"), seq: 3 }), null);
    assert.equal(notes.heldEditsSummary(held, [], { revision: OLD, seq: 1 })?.toRevision, NEW);
  });

  test("livePinOf: the hub judged the pin against a head since squashed: the newer head here stands, the member's edit", () => {
    const pin = { revision: R1, is_stale: true, moved_by: ME, pinned_state: "committed", head_revision: OLD };
    const head = rev(2, ME, { id: NEW, parents: [R1] });
    // The replaced head is gone from the list, or still listed at the head's number (read just before the squash).
    for (const revisions of [[rev(1, AGENT, { id: R1 }), head], [rev(1, AGENT, { id: R1 }), rev(2, ME, { id: OLD, parents: [R1] }), head]]) {
      const live = pins.livePinOf(pin, { head, revisions }, ME);
      assert.equal(live.pin.head_revision, NEW, "never the replaced id, which an answer would name and the hub no longer has");
      assert.equal(live.pin.is_stale, true);
      assert.deepEqual(live.pin.moved_by, ME);
      assert.ok(live.edits >= 1);
    }
  });

  test("livePinOf: a head newer than the one read here (another tab's save) still stands as the hub said", () => {
    const pin = { revision: R1, is_stale: true, moved_by: ME, pinned_state: "committed", head_revision: NEWER };
    const head = rev(2, ME, { id: NEW, parents: [R1] });
    const live = pins.livePinOf(pin, { head, revisions: [rev(1, AGENT, { id: R1 }), head] }, ME);
    assert.equal(live.pin, pin, "the very same object: never laid back to the older head read here");
    // Listed higher than the head here: the hub's word, whatever the ids.
    const above = pins.livePinOf({ ...pin, head_revision: OLD }, { head, revisions: [rev(1, AGENT, { id: R1 }), head, rev(3, ME, { id: OLD })] }, ME);
    assert.equal(above.pin.head_revision, OLD);
  });

  test("livePinOf: ids the hub never minted are never taken for newer", () => {
    const pin = { revision: "rev_1", is_stale: true, moved_by: ME, pinned_state: "committed", head_revision: "rev_4" };
    const head = rev(5, ME);
    assert.equal(pins.livePinOf(pin, { head, revisions: [rev(1, AGENT), head] }, ME).pin, pin);
  });

  test("mergeRevisions: a committed revision at the head's number that is not the head (replaced between two reads) is left out", () => {
    const head = rev(2, ME, { id: NEW, parents: [R1] });
    const proposal = rev(3, AGENT, { id: minted("01MADB"), state: "proposed", parents: [NEW] });
    const merged = facts.mergeRevisions({ head, proposed: [proposal] }, [rev(1, AGENT, { id: R1 }), rev(2, ME, { id: OLD, parents: [R1] })]);
    assert.deepEqual(merged.map((r) => r.id), [proposal.id, NEW, R1]);
    // Compare's summaries laid over the list never bring it back.
    const patched = facts.mergeRevisions({ head, proposed: [] }, [rev(2, ME, { id: OLD })], [rev(2, ME, { id: OLD, change_set_summary: { headline: "x", changed_count: 1, conflict_count: 0 } })]);
    assert.deepEqual(patched.map((r) => r.id), [NEW]);
  });
});
