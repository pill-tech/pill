// Files and references on a deliverable's notes (Add a note, a reply, a draft's edit), and the composer's live waveform
// dictation on each field (waves/active #32206). Here pure and by source, with no page: the per-field store with a
// stand-in uploader (limits, dupes, going / failed / Try again / Stop), when a field's send is on, what each command
// carries (`note_add`, a draft's edit and its explicit clear, a reply), an older hub's refusal said in plain words, the
// reply queue keeping a reply's attachments, and the modules kept free of the hub's line, the router and the recorder.
// In a real Chrome: deliverables-note-attach-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const src = (f) => asEnglish(readFileSync(resolve(import.meta.dirname, "../src", f), "utf8"), { tr: "" });
const flat = (f) => src(f).replace(/\s+/g, "");
const has = (f, code, why) => assert.ok(flat(f).includes(code.replace(/\s+/g, "")), `${f}: ${why ?? code}`);

const [S, M, H, Q, T] = await loadMany(["deliverables/notes/noteAttach", "deliverables/notes/notesModel", "deliverables/holdCompat", "deliverables/replyQueue", "deliverables/types"]);

const ME = { kind: "member", member: "mem_1" };
const THREAD = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const draft = (over = {}) => ({ id: "dnt_d", deliverable: "del_1", revision: "rev_1", selector: { kind: "whole" }, body: "b", author: ME, batch_state: "draft", status: "open", remap_state: "exact", created_at: 1, updated_at: 1, ...over });
const file = (name, type = "application/pdf", size = 2048) => new File([new Uint8Array(size)], name, { type });
const tick = () => new Promise((r) => setTimeout(r, 0));

/** A stand-in upload: each call waits until the test settles it (`ok`, `fail`), and says what it was asked. */
function fakeUploads() {
  const calls = [];
  const up = (f, o) =>
    new Promise((res, rej) => {
      calls.push({ name: o.name, mime: o.mime, o, ok: (id) => res({ id, name: o.name, mime: o.mime }), fail: (why) => rej(new Error(why)), stopped: o.stopped });
    });
  return { up, calls };
}

// ---------------------------------------------------------------------------------------------- the field store

test("references: each once, at most NOTE_REFS_MOST, the file's own thread refused, taken off again", () => {
  const slot = S.noteSlot("del_r", "add");
  assert.equal(S.addNoteRef(slot, { kind: "outcome", id: "out_1", title: "Close Q4" }, THREAD), "");
  assert.equal(S.addNoteRef(slot, { kind: "outcome", id: "out_1", title: "Close Q4" }, THREAD), "", "there already: nothing said, nothing added");
  assert.equal(S.attachedNow(slot).refs.length, 1);
  assert.match(S.addNoteRef(slot, { kind: "thread", id: THREAD, title: "This thread" }, THREAD), /this file's thread/);
  assert.match(S.addNoteRef(slot, { kind: "routine", id: "rtn_1", title: "Nightly" }, null), /Routines need a thread/);
  assert.equal(S.addNoteRef(slot, { kind: "routine", id: "rtn_1", title: "Nightly" }, THREAD), "", "a file with a thread may point at one");
  for (let i = 0; i < 20; i++) S.addNoteRef(slot, { kind: "item", id: `itm_${i}`, title: `Task ${i}` }, THREAD);
  assert.equal(S.attachedNow(slot).refs.length, S.NOTE_REFS_MOST, "never more than the hub takes");
  assert.equal(S.NOTE_REFS_MOST, 12);
  assert.match(S.addNoteRef(slot, { kind: "item", id: "itm_x", title: "One more" }, THREAD), /Up to 12 references/);
  S.removeNoteRef(slot, { kind: "outcome", id: "out_1" });
  assert.ok(!S.attachedNow(slot).refs.some((r) => r.id === "out_1"));
  S.clearNote(slot);
  assert.deepEqual(S.attachedNow(slot), { files: [], refs: [] });
});

test("a file shows itself as its preview only when it is a raster picture: never an SVG, nor a CAD drawing typed as a picture", () => {
  assert.deepEqual([S.previewsItself("image/png", 10), S.previewsItself("image/jpeg", S.THUMB_MOST), S.previewsItself("image/png", S.THUMB_MOST + 1)], [true, true, false]);
  for (const mime of ["image/svg+xml", "image/svg+xml; charset=utf-8", "image/vnd.dxf", "Image/X-DWG", "image/dwg", "application/pdf", ""]) assert.equal(S.previewsItself(mime, 10), false, mime);
});

test("files: going with progress, landed as a chip; failed with why, tried again; stopped; the limit said, never cut silently", async () => {
  const u = fakeUploads();
  S.setNoteUploader(u.up);
  const slot = S.noteSlot("del_f", "reply:dnt_1");
  assert.equal(S.addNoteFiles(slot, [file("brief.pdf"), file("shot.png", "image/png")]), "");
  assert.equal(S.goingNow(slot), 2);
  assert.equal(u.calls.length, 2);
  u.calls[0].o.onProgress(1024);
  assert.equal(S.uploadsNow(slot)[0].loaded, 1024, "how far it is");
  assert.equal(S.canSendNote("words", S.attachedNow(slot), S.goingNow(slot)), false, "nothing sent while a file goes up");
  assert.equal(S.sendWord("Reply", S.goingNow(slot)), "Uploading…");

  u.calls[0].ok("att_brief");
  await tick();
  assert.deepEqual(S.attachedNow(slot).files.map((f) => [f.id, f.name, f.media_type, f.size]), [["att_brief", "brief.pdf", "application/pdf", 2048]]);
  assert.equal(S.goingNow(slot), 1);

  u.calls[1].fail("The hub is full");
  await tick();
  const failed = S.uploadsNow(slot)[0];
  assert.equal(failed.state, "failed");
  assert.equal(failed.why, "The hub is full");
  assert.equal(S.goingNow(slot), 0, "a failed file holds nothing back");
  assert.ok(failed.thumbUrl, "a picture shows itself");
  S.retryNoteUpload(failed.key);
  assert.equal(S.goingNow(slot), 1, "Try again: on its way again, from its own file");
  assert.equal(u.calls.length, 3);
  u.calls[2].ok("att_shot");
  await tick();
  assert.deepEqual(S.attachedNow(slot).files.map((f) => f.id), ["att_brief", "att_shot"]);
  assert.ok(S.attachedNow(slot).files[1].thumbUrl, "its preview kept with it");
  assert.equal(S.sendWord("Reply", S.goingNow(slot)), "Reply");

  // Stop: nothing more of it is sent, and it is taken off; landing after that changes nothing.
  S.addNoteFiles(slot, [file("big.mov", "video/quicktime")]);
  const going = S.uploadsNow(slot)[0];
  S.cancelNoteUpload(going.key);
  assert.equal(u.calls[3].stopped(), true, "the upload is told it was stopped");
  assert.equal(S.uploadsNow(slot).length, 0);
  u.calls[3].ok("att_big");
  await tick();
  assert.ok(!S.attachedNow(slot).files.some((f) => f.id === "att_big"));
  // A failed one taken off (Remove).
  S.addNoteFiles(slot, [file("x.txt", "text/plain")]);
  u.calls[4].fail("Couldn't upload x.txt");
  await tick();
  S.cancelNoteUpload(S.uploadsNow(slot)[0].key);
  assert.equal(S.uploadsNow(slot).length, 0);

  // The same id landing twice is one file.
  S.addNoteFiles(slot, [file("brief.pdf")]);
  u.calls[5].ok("att_brief");
  await tick();
  assert.equal(S.attachedNow(slot).files.filter((f) => f.id === "att_brief").length, 1);

  // At most NOTE_FILES_MOST, those going up counted: the rest said.
  S.removeNoteFile(slot, "att_shot");
  assert.deepEqual(S.attachedNow(slot).files.map((f) => f.id), ["att_brief"]);
  const many = Array.from({ length: 30 }, (_, i) => file(`f${i}.txt`, "text/plain", 10));
  assert.equal(S.addNoteFiles(slot, many), "Up to 24 files, so 7 weren't added.");
  assert.equal(S.goingNow(slot), 23);
  assert.equal(S.addNoteFiles(slot, [file("more.txt", "text/plain")]), "Up to 24 files. Remove one to add another.");
  S.clearNote(slot);
  assert.equal(S.goingNow(slot), 0, "put away: what still went up stops");
  assert.ok(u.calls.slice(-23).every((c) => c.stopped()));
  S.setNoteUploader(null);
});

test("moveNote: a field's files keep their previews and a file still going up lands in the field it moved to (Wave E2 M6)", async () => {
  const revoked = [];
  const was = URL.revokeObjectURL;
  URL.revokeObjectURL = (u) => (revoked.push(u), was.call(URL, u));
  const calls = [];
  S.setNoteUploader((f, o) => new Promise((ok, no) => calls.push({ name: f.name, o, ok: () => ok({ id: `att_${f.name}` }), no: () => no(new Error("Couldn't upload")) })));
  const settle = () => new Promise((r) => setTimeout(r, 0));
  const png = (name) => new File(["x"], name, { type: "image/png" });
  const from = S.noteSlot("del_m", "edit:opt:dnt:1");
  const to = S.noteSlot("del_m", "edit:dnt_1");
  const other = S.noteSlot("del_m", "add");
  try {
    S.addNoteFiles(from, [png("done"), png("going"), png("bad")]);
    S.addNoteFiles(other, [png("else")]);
    S.addNoteRef(from, { kind: "item", id: "itm_1", title: "Fix drag" });
    calls[0].ok();
    calls[2].no();
    await settle();
    const thumb = S.attachedNow(from).files[0].thumbUrl;
    const goingThumb = S.uploadsNow(from).find((u) => u.name === "going").thumbUrl;
    assert.ok(thumb && goingThumb, "both have previews");

    S.moveNote(from, to);
    assert.deepEqual(revoked, [], "no preview let go of");
    assert.deepEqual([S.attachedNow(from).files.length, S.attachedNow(from).refs.length, S.uploadsNow(from).length], [0, 0, 0], "nothing left behind");
    assert.equal(S.attachedNow(to).files[0].thumbUrl, thumb);
    assert.deepEqual(S.attachedNow(to).refs.map((r) => r.id), ["itm_1"]);
    assert.deepEqual([S.goingNow(to), S.failedNow(to), S.goingNow(other)], [1, 1, 1], "going and failed go with it; another field's stays");
    assert.equal(calls[1].o.stopped(), false, "never stopped");
    calls[1].o.onProgress(1);
    assert.equal(S.uploadsNow(to).find((u) => u.name === "going").loaded, 1, "its progress still counts");

    // The point of it: started under the old field, it lands in the one that is open.
    calls[1].ok();
    await settle();
    assert.deepEqual(S.attachedNow(to).files.map((f) => f.id), ["att_done", "att_going"]);
    assert.equal(S.attachedNow(to).files[1].thumbUrl, goingThumb);
    assert.equal(S.attachedNow(from).files.length, 0, "never in the field that is gone");
    // One that failed is tried again from where it is now.
    S.retryNoteUpload(S.uploadsNow(to)[0].key);
    calls[4].ok();
    await settle();
    assert.deepEqual(S.attachedNow(to).files.map((f) => f.id), ["att_done", "att_going", "att_bad"]);

    S.moveNote(to, to);
    assert.equal(S.attachedNow(to).files.length, 3, "onto itself: as it was");
    S.moveNote(S.noteSlot("del_m", "edit:none"), to);
    assert.equal(S.attachedNow(to).files.length, 0, "what the target held goes, as when it is seeded");
    assert.ok(revoked.includes(thumb), "and its previews with it");
  } finally {
    for (const x of [from, to, other]) S.clearNote(x);
    S.setNoteUploader(null);
    URL.revokeObjectURL = was;
  }
});

test("a field's send: on with words, or a file or a reference; never while a file goes up", () => {
  const none = { files: [], refs: [] };
  assert.equal(S.canSendNote("", none), false);
  assert.equal(S.canSendNote("   ", none), false);
  assert.equal(S.canSendNote("Check this", none), true);
  assert.equal(S.canSendNote("", { files: [{ id: "att_1", name: "a.pdf", media_type: "application/pdf", size: 1 }], refs: [] }), true);
  assert.equal(S.canSendNote("", { files: [], refs: [{ kind: "item", id: "itm_1", title: "T" }] }), true);
  assert.equal(S.canSendNote("words", none, 1), false);
  assert.equal(S.canSendNote("words", none, 0, 1), false, "never while a file failed: retried or taken off first");
  assert.equal(S.failedFirst(), "Retry or remove failed uploads first");
  // The words' own check takes an attachment for words.
  assert.equal(T.noteBodyError(""), "Write something first");
  assert.equal(T.noteBodyError("", true), null);
  assert.equal(T.noteBodyError("x".repeat(25_001), true), null, "never for its length (#37386)");
});

test("seeded from a draft or a waiting reply; what was sent taken off, what came meanwhile kept", () => {
  const slot = S.noteSlot("del_s", "edit:dnt_d");
  const n = draft({ files: ["att_1", "att_2"], stored: [{ id: "att_1", name: "a.png", mime: "image/png", size: 10 }, { id: "att_2", name: "b.pdf", mime: "application/pdf", size: 20 }], refs: [{ kind: "task", id: "itm_1", title: "Fix totals", read_with: ["item_read"] }] });
  S.seedNote(slot, { files: S.heldFiles(n.files, n.stored), refs: S.heldRefs(n.refs) });
  assert.deepEqual(S.attachedNow(slot).files, [
    { id: "att_1", name: "a.png", media_type: "image/png", size: 10 },
    { id: "att_2", name: "b.pdf", media_type: "application/pdf", size: 20 },
  ]);
  assert.deepEqual(S.attachedNow(slot).refs, [{ kind: "item", id: "itm_1", title: "Fix totals" }], "the hub's `task` held as the wire's `item`");
  assert.deepEqual(S.carriedFrom(S.attachedNow(slot)), { files: ["att_1", "att_2"], refs: [{ kind: "item", id: "itm_1" }] });
  assert.deepEqual(S.storedOf(S.attachedNow(slot).files), n.stored);
  assert.deepEqual(S.heldFiles(["att_9"], []), [{ id: "att_9", name: "", media_type: "", size: 0 }], "a file the hub has not said: by its id");
  S.addNoteRef(slot, { kind: "outcome", id: "out_2", title: "Q4" }, THREAD);
  S.dropSent(slot, { files: ["att_1", "att_2"], refs: [{ kind: "item", id: "itm_1" }] });
  assert.deepEqual(S.attachedNow(slot), { files: [], refs: [{ kind: "outcome", id: "out_2", title: "Q4" }] });
  S.clearNote(slot);
});

test("a file that failed holds the field's send: counted until it is tried again or taken off", async () => {
  const calls = [];
  S.setNoteUploader((f, o) => new Promise((res, rej) => calls.push({ ok: () => res({ id: "att_ok" }), fail: () => rej(new Error("Couldn't upload")) })));
  const slot = S.noteSlot("del_failed", "add");
  S.addNoteFiles(slot, [file("a.pdf")]);
  calls[0].fail();
  await tick();
  assert.equal(S.failedNow(slot), 1);
  assert.equal(S.failedOf(slot), 1);
  assert.equal(S.canSendNote("words", S.attachedNow(slot), S.goingNow(slot), S.failedNow(slot)), false, "the words wait for it");
  S.retryNoteUpload(S.uploadsNow(slot)[0].key);
  assert.equal(S.failedNow(slot), 0, "tried again: on its way");
  calls[1].fail();
  await tick();
  S.cancelNoteUpload(S.uploadsNow(slot)[0].key);
  assert.equal(S.failedNow(slot), 0, "taken off: nothing waits");
  assert.equal(S.canSendNote("words", S.attachedNow(slot), S.goingNow(slot), S.failedNow(slot)), true);
  S.clearNote(slot);
  S.setNoteUploader(null);
});

test("references resolved as `task` and `discussion` go back as the wire's `item` and `thread` (P2-3)", () => {
  const n = draft({ body: "Tie these together", refs: [{ kind: "task", id: "itm_1", title: "Fix totals", read_with: [] }, { kind: "discussion", id: "thr_d", title: "Ledger chat", read_with: [] }] });
  assert.deepEqual(M.carriedOf(n).refs, [{ kind: "item", id: "itm_1" }, { kind: "thread", id: "thr_d" }]);
  assert.deepEqual(S.heldRefs(n.refs).map((r) => r.kind), ["item", "thread"]);
  // The draft's edit opens with them, one more is added, Save: every one by its wire kind.
  const slot = S.noteSlot("del_k", "edit:dnt_d");
  S.seedNote(slot, { files: [], refs: S.heldRefs(n.refs) });
  assert.equal(S.addNoteRef(slot, { kind: "outcome", id: "out_1", title: "Q4" }, THREAD), "");
  const plan = M.planDraftEdit(n, "Tie these together", ME, false, S.carriedFrom(S.attachedNow(slot)));
  assert.deepEqual(plan.args.refs, [{ kind: "item", id: "itm_1" }, { kind: "thread", id: "thr_d" }, { kind: "outcome", id: "out_1" }]);
  // Unchanged but for their kinds: nothing to send of them.
  assert.equal("refs" in M.planDraftEdit(n, "x", ME, false, M.carriedOf(n)).args, false);
  S.clearNote(slot);
});

// ------------------------------------------------------------------------------------------- what is sent

test("carriedArgs: files and refs only when there are some, each once", () => {
  assert.deepEqual(M.carriedArgs({ files: [], refs: [] }), {}, "an older hub never sees them empty");
  assert.deepEqual(M.carriedArgs(undefined), {});
  assert.deepEqual(M.carriedArgs({ files: ["att_1", "att_1", "att_2"], refs: [{ kind: "item", id: "itm_1", title: "T" }, { kind: "item", id: "itm_1" }] }), { files: ["att_1", "att_2"], refs: [{ kind: "item", id: "itm_1" }] }, "each once, `{ kind, id }` alone");
});

test("a draft's edit: files and refs only where they changed, `[]` when the last was taken off; no words with an attachment", () => {
  const had = draft({ body: "Old", files: ["att_1"], stored: [{ id: "att_1", name: "a.pdf", mime: "application/pdf", size: 1 }], refs: [{ kind: "task", id: "itm_1", title: "T", read_with: [] }] });
  const same = M.planDraftEdit(had, "New words", ME, false, { files: ["att_1"], refs: [{ kind: "item", id: "itm_1" }] });
  assert.deepEqual(same, { ok: true, command: "deliverable.note_update", args: { note: "dnt_d", body: "New words" } }, "unchanged: the draft keeps its own");
  const more = M.planDraftEdit(had, "New words", ME, true, { files: ["att_1", "att_2"], refs: [{ kind: "item", id: "itm_1" }] });
  assert.deepEqual(more.args, { note: "dnt_d", body: "New words", files: ["att_1", "att_2"], voice: true }, "the whole new list, replacing the old");
  const cleared = M.planDraftEdit(had, "Only words now", ME, false, { files: [], refs: [] });
  assert.deepEqual(cleared.args, { note: "dnt_d", body: "Only words now", files: [], refs: [] }, "taken off: `[]` clears them");
  const wordless = M.planDraftEdit(had, "", ME, false, { files: ["att_1"], refs: [] });
  assert.equal(wordless.ok, true, "a draft that keeps a file may have no words");
  assert.deepEqual(wordless.args, { note: "dnt_d", body: "", refs: [] });
  assert.equal(M.planDraftEdit(had, "  ", ME, false, { files: [], refs: [] }).ok, false, "nothing left at all: refused");
  assert.equal(M.planDraftEdit(had, "", ME).ok, true, "left out: what it carries stays, so no words are needed");
  assert.equal(M.planDraftEdit(draft(), "", ME).ok, false, "a draft with nothing: words needed, as before");
  assert.deepEqual(M.draftCarried({ files: ["a", "b"] }, { files: ["b", "a"] }), { files: ["b", "a"] }, "an order changed is a change");
});

test("an older hub that refuses `files` or `refs`: said in plain words, the note never sent again without them", async () => {
  assert.equal(H.unknownAttachField("deliverable.note_add", "invalid: unknown field `files`, expected one of `deliverable`"), true);
  assert.equal(H.unknownAttachField("deliverable.note_update", "unknown field 'refs', expected"), true);
  assert.equal(H.unknownAttachField("deliverable.note_update", "unknown field `filesystem`"), false);
  // A batch's replies carry them too (#36396): a hub that takes replies but not what they carry is said as plainly.
  assert.equal(H.unknownAttachField("deliverable.note_send_batch", "unknown field `files`"), true);
  assert.equal(H.unknownAttachField("deliverable.answer_review", "unknown field `refs`"), true);
  assert.equal(H.unknownAttachField("deliverable.pin", "unknown field `files`"), false);
  const calls = [];
  const old = async (name, args) => {
    calls.push(args);
    if ("files" in args || "refs" in args) throw new Error("invalid: unknown field `files`, expected one of `deliverable`, `body`");
    return { ok: true };
  };
  await assert.rejects(H.sendAttachAware("deliverable.note_add", { deliverable: "del_1", body: "", files: ["att_1"] }, old), (e) => e.message === H.attachUntaken());
  assert.equal(calls.length, 1, "asked once; never sent again with its files dropped");
  assert.match(H.attachUntaken(), /can't take attachments on notes yet/);
  assert.deepEqual(await H.sendAttachAware("deliverable.note_add", { deliverable: "del_1", body: "Typed" }, old), { ok: true }, "a note with none goes as always");
  await assert.rejects(
    H.sendAttachAware("deliverable.note_add", { files: ["att_1"] }, async () => {
      throw new Error("not found: att_1");
    }),
    /not found: att_1/,
    "any other refusal is the caller's",
  );
  assert.deepEqual(H.withoutEmptyAttach({ note: "n", reply: "x", files: [], refs: [], stored: [{}] }), { note: "n", reply: "x" });
  assert.deepEqual(H.withoutEmptyAttach({ note: "n", body: "x", files: [], refs: [] }, { files: true }), { note: "n", body: "x", files: [] }, "a draft's clear keeps its `[]`");
  assert.equal(H.carriesAttach({ files: [] }), true);
  assert.equal(H.carriesAttach({ body: "x" }), false);
});

test("the reply queue keeps a reply's files and references with its words, across remounts, and sends them", async () => {
  const at = { files: ["att_1"], stored: [{ id: "att_1", name: "shot.png", mime: "image/png", size: 100 }], refs: [{ kind: "item", id: "itm_1", title: "Fix totals" }] };
  Q.queueReply("del_q", "dnt_1", "", false, false, at);
  Q.queueReply("del_q", "dnt_2", "Typed only");
  assert.equal(Q.queuedReplies("del_q").get("dnt_1"), "", "no words: still waits");
  assert.deepEqual(Q.queuedAttached("del_q").get("dnt_1"), at);
  assert.equal(Q.queuedAttached("del_q").has("dnt_2"), false);
  at.files.push("att_mut");
  assert.deepEqual(Q.queuedAttached("del_q").get("dnt_1").files, ["att_1"], "a copy kept, never the field's own list");
  const send = Q.takeBatchReplies("del_q");
  assert.deepEqual(send.replies, [
    { note: "dnt_1", body: "", files: ["att_1"], refs: [{ kind: "item", id: "itm_1" }] },
    { note: "dnt_2", body: "Typed only" },
  ]);
  send.done(true);
  assert.equal(Q.queuedReplies("del_q").size, 0);
  assert.equal(Q.queuedAttached("del_q").size, 0, "gone with the words");

  // Dropped: its attachments go too; written again with none: none kept.
  Q.queueReply("del_q", "dnt_3", "x", false, false, at);
  Q.queueReply("del_q", "dnt_3", null);
  assert.equal(Q.queuedAttached("del_q").size, 0);
  Q.queueReply("del_q", "dnt_3", "y", false, false, { files: [], stored: [], refs: [] });
  assert.equal(Q.queuedAttached("del_q").size, 0);
  Q.clearReplies("del_q");

  // Changed while on its way (the same words, a file more): the new one waits for the next Send, never dropped.
  Q.queueReply("del_w", "dnt_1", "Same", false, false, { files: ["att_1"], stored: [], refs: [] });
  const one = Q.takeBatchReplies("del_w");
  Q.queueReply("del_w", "dnt_1", "Same", false, false, { files: ["att_1", "att_2"], stored: [], refs: [] });
  one.done(true);
  assert.deepEqual(Q.queuedAttached("del_w").get("dnt_1").files, ["att_1", "att_2"], "the newer reply still waits");
  Q.clearReplies("del_w");

  // An older hub: said in plain words, the reply kept to send again.
  Q.queueReply("del_o", "dnt_1", "", false, false, at);
  const refused = Q.takeBatchReplies("del_o");
  await assert.rejects(
    H.sendRepliesAware(
      "deliverable.note_send_batch",
      { deliverable: "del_o", notes: [], replies: refused.replies },
      async () => {
        throw new Error("unknown field `files`, expected one of `note`, `body`");
      },
      H.repliesState(),
    ),
    (e) => e.message === H.attachUntaken(),
  );
  refused.done(false);
  assert.equal(Q.queuedReplies("del_o").has("dnt_1"), true, "never lost");
  assert.deepEqual(Q.takeBatchReplies("del_o").replies.map((r) => r.note), ["dnt_1"], "free for the next send");
  Q.clearReplies("del_o");
});

// ----------------------------------------------------------------------------------------------------- by source

test("a batch's replies carry their files and references (#36396): attachment-only ones too, an older hub's one-by-one too", async () => {
  const at = { files: ["att_1"], stored: [{ id: "att_1", name: "a.png", mime: "image/png", size: 1 }], refs: [{ kind: "outcome", id: "out_1", title: "Close Q4" }] };
  Q.queueReply("dlv_b", "dnt_1", "", false, true, at);
  Q.queueReply("dlv_b", "dnt_2", "Words only", true);
  Q.queueReply("dlv_b", "dnt_3", "   ");
  const batch = Q.takeBatchReplies("dlv_b");
  assert.deepEqual(batch.replies, [
    { note: "dnt_1", body: "", reopen: true, files: ["att_1"], refs: [{ kind: "outcome", id: "out_1" }] },
    { note: "dnt_2", body: "Words only", voice: true },
  ], "an attachment-only reply goes with what it carries; a blank one with nothing stays queued; never `stored`");
  // A batch took them: each leaves its queue, unless it changed since it was taken (its attachments too).
  Q.queueReply("dlv_b", "dnt_1", "", false, true, { ...at, files: ["att_1", "att_2"] });
  batch.done(true);
  assert.equal(Q.queuedReplies("dlv_b").has("dnt_1"), true, "changed since: it waits for the next Send");
  assert.equal(Q.queuedReplies("dlv_b").has("dnt_2"), false);
  Q.clearReplies("dlv_b");
  assert.equal(Q.queuedAttached("dlv_b").size, 0);

  // An older hub with no batch replies takes no attachments on a reply either: said in plain words before anything is
  // written, no reopen nor plain reply sent on its own.
  const calls = [];
  const written = [];
  const old = async (name, args) => {
    calls.push([name, args]);
    if (name === "deliverable.note_send_batch" && args.replies) throw new Error("invalid: unknown field `replies`, expected one of `deliverable`");
    return {};
  };
  const carrying = { deliverable: "d", notes: [], replies: [{ note: "n0", body: "plain", reopen: true }, { note: "n1", body: "", reopen: true, files: ["att_1"], refs: [{ kind: "outcome", id: "out_1" }] }] };
  await assert.rejects(H.sendRepliesAware("deliverable.note_send_batch", carrying, old, H.repliesState(), (note) => written.push(note)), (e) => e.message === H.attachUntaken());
  assert.deepEqual(calls.map(([n]) => n), ["deliverable.note_send_batch"], "no note_update before the refusal");
  assert.deepEqual(written, []);
  // Known to be older already: refused at once, nothing sent.
  const known = H.repliesState();
  known.set(false);
  calls.length = 0;
  await assert.rejects(H.sendRepliesAware("deliverable.note_send_batch", carrying, old, known, () => undefined), (e) => e.message === H.attachUntaken());
  assert.deepEqual(calls, []);
  // A hub that takes replies but not what they carry: said in plain words, never sent again without them.
  let tries = 0;
  const noFiles = async () => {
    tries++;
    throw new Error("invalid: unknown field `files`, expected one of `note`, `body`");
  };
  await assert.rejects(H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "d", notes: [], replies: [{ note: "n1", body: "", files: ["att_1"] }] }, noFiles, H.repliesState(), () => undefined), (e) => e.message === H.attachUntaken());
  assert.equal(tries, 1);
  // planSendUpdates keeps an attachment-only reply in the batch.
  const plan = M.planSendUpdates("dlv_b", [], { kind: "member", member: "mem_1" }, undefined, null, "", [{ note: "dnt_1", body: "", files: ["att_1"] }]);
  assert.equal(plan.ok, true);
  assert.deepEqual(plan.args.replies, [{ note: "dnt_1", body: "", files: ["att_1"] }]);
});

test("source: Notes stays free of the hub's line, the router and the recorder; the app hands them in", () => {
  for (const f of ["deliverables/mic.tsx", "deliverables/notes/NotesOverlay.tsx", "deliverables/notes/NoteAttach.tsx", "deliverables/notes/noteAttach.ts"]) {
    const s = src(f);
    assert.doesNotMatch(s, /from\s*["'](\.\.\/)+(sync|route)["']/, `${f}: no hub line, no router`);
    assert.doesNotMatch(s, /from\s*["'][^"']*dictation\/(record|VoiceButton|voiceHost)["']/, `${f}: no recorder`);
    assert.doesNotMatch(s, /from\s*["'][^"']*attach\/(drag|entities|Chips|transfer)["']/, `${f}: the app's attach parts are the host's`);
    assert.doesNotMatch(s, /from\s*["'][^"']*asks\/(held|fileUploads|FileUpload|NoteAttach|noteAttach)["']/, `${f}: never the asks' own store`);
  }
  const app = flat("App.tsx");
  const mic = app.indexOf("registerDeliverableMic(VoiceButton);");
  const host = app.indexOf("registerDeliverableVoiceHost({useVoiceHost,VoiceBar,VoiceNotice});");
  has("deliverables/ready.ts", 'import("./notes/noteAttachRegistry")');
  has("deliverables/ready.ts", "m.bootDeliverables(); notes.bootNoteAttach();");
  assert.ok(!app.includes("bootNoteAttach"), "Attach is handed in with the adapters, before anything draws a file: no part of the first screen");
  assert.ok(!app.includes("bootDeliverables"), "the adapters come with the first screen that may draw a file, never with the app (deliverables/ready.ts)");
  assert.ok(mic >= 0 && host > mic && host - mic < 60, "the composer's parts right beside the mic");
  // The registry is the one that holds the hub's parts.
  const reg = "deliverables/notes/noteAttachRegistry.tsx";
  for (const part of ["uploadFile(", "<NoteRefPicker", "openEntity(kind, id)", "useKeptPicture(id, mime, size)", "readKept(null, id, {})", "registerNoteAttach(makeNoteAttachHost());"]) has(reg, part);
  has("deliverables/notes/noteRefPicker.ts", 'later(() => import("../../attach/RefPicker"), "RefPicker", nothing)');
  // Only a deliverable the hub keeps: a bridged file (an ask's answer, a thread's draft) has no Attach.
  has("deliverables/DeliverableView.tsx", "attachmentsEnabled={isDeliverable()}");
  has("deliverables/DeliverableView.tsx", "sendCommand={isDeliverable() ? sendNoting : bridgedSend()}");
  has("deliverables/DeliverableSurface.tsx", 'const attachable = () => notesWritable() && (props.attachmentsEnabled ?? props.deliverable.id.startsWith("del_"));');
  has("deliverables/DeliverableSurface.tsx", "attachmentsEnabled={attachable()}");
  has("deliverables/DeliverableSurface.tsx", "Object.assign(args, carriedArgs(carried));");
  has("deliverables/notes/NotesOverlay.tsx", "const attachOn = () => !!props.attachmentsEnabled && !!props.deliverableId && hasNoteAttach();");
  // Gone: a reply's and an edit's attachments let go of (uploads stopped, previews revoked); Add note's kept.
  has("deliverables/notes/NotesOverlay.tsx", "onCleanup(() => { gone = true; const e = editing(); const r = replying(); if (e) clearNote(slotOf(`edit:${e}`)); if (r) clearNote(slotOf(`reply:${r}`)); });");
  // Saved, the edit closes at once (Wave E2: the draft drawn with its new words before the hub answers); gone, a late
  // refusal says nothing in a Notes torn down.
  has("deliverables/notes/NotesOverlay.tsx", "const going = props.onEdit(n, said.body, spoken, carried, shownOf(said.held)); closeEdit(n);");
  has("deliverables/notes/NotesOverlay.tsx", 'void going.catch((e: unknown) => { if (gone) return; setError({ what: "Edit not saved", why: words(e) });');
  // Nothing locks the chips while a note goes (Wave E2): the field is empty and ready for the next one at once.
  has("deliverables/notes/NotesOverlay.tsx", "<NoteChips slot={a.slot()} said={saidOf(a)} back={back} />");
  // A failed upload holds each send, said on the field's line.
  for (const k of ["addAtt", "editAtt", "replyAtt"]) has("deliverables/notes/NotesOverlay.tsx", `!noFailed(${k}, slot)`);
  has("deliverables/notes/NotesOverlay.tsx", "a.setSaid(failedFirst());");
  // A reply's references are resolved against the thread the batch tells, as a new note's are.
  has("deliverables/notes/NotesOverlay.tsx", "const replyAtt = kit(() => slotOf(`reply:${replying() ?? \"\"}`));");
  assert.doesNotMatch(src("deliverables/notes/NotesOverlay.tsx"), /replyThread|replyNote/);
  has("deliverables/notes/NotesOverlay.tsx", "thread={a.thread()}");
  assert.doesNotMatch(src("deliverables/notes/NoteAttach.tsx"), /openKindOf/, "the asks' own openKind, never a copy");
  // Each field: the paperclip beside the mic, the chips above its buttons, the window outside its form, drops and pastes.
  const notes = "deliverables/notes/NotesOverlay.tsx";
  for (const k of ["addAtt", "replyAtt", "editAtt"]) {
    has(notes, `{clip(${k})}`);
    has(notes, `{chips(${k},`);
    has(notes, `{picker(${k})}`);
    has(notes, `{...dropOn(${k})}`);
    has(notes, `data-drag={dragged(${k})}`);
  }
  // Read back under each kind of note and reply, and no empty line where there are no words.
  for (const s of ["{saved(n)}", "{saved(r)}", "{saved(props.replyAttached?.get(id()))}"]) has(notes, s);
  has(notes, '<Show when={n.body}><p class="dlv-note-body" lang={bodyLang(n.body)}>{n.body}</p></Show>');
  has(notes, '<Show when={reply}><p class="dlv-note-body">{reply}</p></Show>');
  // Drag and drop: an outline, a depth count, and the drop taken here only.
  const zone = flat("deliverables/notes/NoteAttach.tsx");
  for (const part of ["depth++;", "depth=Math.max(0,depth-1);", "e.stopPropagation();", "captureGhostFilePaste(e,"]) assert.ok(zone.includes(part), part);
  const rail = flat("deliverables/notes/notes-rail.css");
  // Dragged over: a tint of the ink on the composer's own soft container (#49152's anti-boxy rule: no dashed ring).
  assert.ok(rail.includes(".dlv-notes-list:is(.dlv-reply-compose,.dlv-edit-compose)[data-drag],.dlv-notes-list.dlv-notes-field[data-drag]>.dlv-compose-box{background-image:linear-gradient(color-mix(insrgb,var(--u-text)8%,transparent),color-mix(insrgb,var(--u-text)8%,transparent))}"), "tinted while dragged over");
  // On the sheet that tint over the panel is a selected card's own fill: its composer takes twice it, inside the sheet's block.
  const sheet = rail.slice(rail.indexOf("@containerdlv(max-width:719px){"), rail.indexOf(".dlv-notes-list.dlv-att-clip{"));
  assert.ok(sheet.includes(".dlv-notes-list.dlv-note.is-selected:is(.dlv-reply-compose,.dlv-edit-compose)[data-drag]{background-image:linear-gradient(color-mix(insrgb,var(--u-text)16%,transparent),color-mix(insrgb,var(--u-text)16%,transparent))}"), "a selected card's composer stands off it while dragged over");
  assert.ok(rail.includes("@media(pointer:coarse){.dlv-notes-list.dlv-att-clip{width:44px;height:44px;min-width:44px}"), "Attach a finger's 44");
  assert.ok(rail.includes('.dlv-notes-list.dlv-att-clip:is(html[data-u-at="phone"]*,.dlv[data-placement=mobile]*){width:44px;height:44px;min-width:44px}'), "and on a phone");
  assert.doesNotMatch(src("deliverables/notes/notes-rail.css"), /outline/, "no ring of its own");
  assert.ok(rail.includes("{flex:11calc(50%-3px);max-width:calc(50%-3px)}"), "two chips to a line on a phone");
  assert.ok(rail.includes(".dlv-notes-list.dlv-note>.dlv-att-saved{margin-block:4px0;margin-inline:0}"), "read back on the card's one inner edge (#36396)");
  // Pill geometry: a chip, its buttons and its thumbnail are capsules, never small squares.
  for (const r of [".dlv-att-f{display:flex", ".dlv-att-x{display:inline-grid", ".dlv-att-r{flex:none"]) {
    const at = rail.indexOf(`.dlv-notes-list${r}`);
    assert.ok(at >= 0 && rail.slice(at, rail.indexOf("}", at)).includes("border-radius:var(--u-r-pill)"), `${r}: a pill`);
  }
  assert.ok(rail.includes(".dlv-notes-list.dlv-att-saved.dlv-att-o{padding-inline:6px10px}"), "a mark never hugs its pill's edge");
  // A phone's new note is #49152's one capsule: the words and its buttons in a row, the chips a line of their own under
  // them inside it, the waveform bar across it.
  const phone = ".dlv-notes-list>.dlv-notes-field:is(.dlv[data-placement=mobile]*)>.dlv-compose-box";
  for (const [el, rule] of [["", "{flex-wrap:wrap}"], [">.dlv-att", "{order:1;flex:11100%;"], [">.vcb", "{flex:11100%}"]]) assert.ok(rail.includes(`${phone}${el}${rule}`), `phone: ${el || "the capsule"}`);
  // The clip takes the mic's step in at a composer's toolbar start, the mic close beside it.
  assert.ok(rail.includes(".dlv-notes-list:is(.dlv-row-actions,.dlv-compose-acts)>.dlv-att-clip:first-child{margin-inline-start:-4px}"), "the clip on the toolbar's start");
  assert.doesNotMatch(src("deliverables/notes/notes-rail.css").replace(/\/\*[\s\S]*?\*\//g, ""), /#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i, "the app's own tokens only");
});
