// Files and references on the comment beside an answer (#16253): what an answer sends of them (`note_files`,
// `note_refs`, never `note_stored`, which the hub fills), uploads kept apart from a `file` part's (`slot: "note"`,
// `Held.noteFiles`, `Held.noteUploading`), references each once and at most 12, the comment's × putting all of it away
// and stopping what goes up, a row of Needs you holding its tick while one goes up and saying the comment it sends, and
// an answered comment read back with its files and references. Pure: no page, no hub.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "./ts.mjs";

const STUBS = {
  "../sync": 'const the = () => { throw new Error("no engine in a unit test"); }; const mayCrossRelay = () => false; const isSlowRelay = () => false; const lineTakesBytes = () => false; const send = () => { throw new Error("no hub"); };',
  "../attach/format": "const plainReason = (_r, fallback) => fallback;",
  "../attach/transfer":
    'class UploadStopped extends Error {} const inTurn = (f) => f(); const uploadFile = (_send, _file, name, mime, o) => new Promise((ok, no) => { globalThis.__ups.push({ name, o, ok: () => ok({ id: `att_${name}`, name, mime }), no }); });',
};
const flush = () => new Promise((r) => setTimeout(r, 0));
const png = (name) => new File(["\x89PNG" + name], name, { type: "image/png" });
const pdf = (name) => new File(["%PDF " + name], name, { type: "application/pdf" });

test("what a comment sends: its files and references, each once, left out when it carries none", async () => {
  const W = await load("asks/noteWords");
  assert.deepEqual(W.noteCarried({}), {});
  assert.deepEqual(W.noteCarried({ noteFiles: [], noteRefs: [] }), {});
  const h = {
    noteFiles: [
      { id: "att_1", name: "a.png", media_type: "image/png", size: 3 },
      { id: "att_1", name: "a.png", media_type: "image/png", size: 3 },
      { id: "att_2", name: "b.pdf", media_type: "application/pdf", size: 9 },
    ],
    noteRefs: [
      { kind: "item", id: "itm_1", title: "Book the venue" },
      { kind: "thread", id: "thr_1", title: "Launch" },
      { kind: "item", id: "itm_1", title: "again" },
    ],
  };
  assert.deepEqual(W.noteCarried(h), {
    note_files: ["att_1", "att_2"],
    note_refs: [
      { kind: "item", id: "itm_1" },
      { kind: "thread", id: "thr_1" },
    ],
  });
  assert.equal("note_stored" in W.noteCarried(h), false, "never what the hub kept: it fills that itself");
  assert.equal(W.carriesNote(h), true);
  assert.equal(W.carriesNote({ note: "words only" }), false);
  assert.equal(W.noteGoing({ noteUploading: 1 }), true);
  assert.equal(W.noteGoing({ noteUploading: 0, uploading: 3 }), false, "a file part's own uploads are not the comment's");
  assert.equal(W.NOTE_UPLOADING(), "Uploading…");
});

test("references: none twice, at most 12, said when one more would not fit", async () => {
  const W = await load("asks/noteWords");
  const r = (i) => ({ kind: "project", id: `prj_${i}`, title: `P${i}` });
  let list = [];
  for (let i = 0; i < 12; i++) list = W.withRef(list, r(i)).list;
  assert.equal(list.length, 12);
  assert.deepEqual(W.withRef(list, r(3)), { list, said: "" }, "already there: nothing said");
  assert.deepEqual(W.withRef(list, r(99)), { list, said: "Up to 12 references. Remove one to add another." });
  assert.equal(W.withRef([{ kind: "thread", id: "x", title: "" }], { kind: "project", id: "x", title: "" }).list.length, 2, "by kind and id");
  // Read back as the hub resolved them: a task opens as an item, a discussion as a thread.
  assert.equal(W.openKind("task"), "item");
  assert.equal(W.openKind("discussion"), "thread");
  assert.equal(W.openKind("project"), "project");
});

test("an answered comment reads back its files and references from the answer, tolerating what an older hub left out", async () => {
  const W = await load("asks/noteWords");
  assert.deepEqual(W.savedRefs(null), []);
  assert.deepEqual(W.savedRefs({ note_refs: [{ kind: "task", id: "itm_1", title: "Book", read_with: ["record_rows"] }, { kind: "task", id: "itm_1" }, null, { kind: "x" }] }), [{ kind: "task", id: "itm_1", title: "Book" }]);
  assert.equal(W.savedNoteFiles({ note: "only words" }), null);
  assert.deepEqual(W.savedNoteFiles({ note_files: ["att_1", 7], note_stored: [{ id: "att_1", name: "a.png", mime: "image/png", size: 3 }] }), {
    kind: "files",
    files: ["att_1"],
    stored: [{ id: "att_1", name: "a.png", mime: "image/png", size: 3 }],
  });
  assert.deepEqual(W.savedNoteFiles({ note_files: ["att_1"] }), { kind: "files", files: ["att_1"], stored: [] }, "drawn ahead of the hub: no stored yet");
});

test("comment uploads land in noteFiles, apart from a file part's, and hold the answer while they go", async () => {
  const [U, H] = await loadMany(["asks/fileUploads", "asks/held"], STUBS);
  globalThis.__ups = [];
  const ask = "ask-note-slot";
  // The part's own file and two of the comment's, at once.
  U.startUploads(ask, "f", [pdf("contract.pdf")], false);
  assert.equal(U.startUploads(ask, "f", [png("shot.png"), pdf("notes.pdf")], false, "note"), "", "the comment always takes several");
  assert.deepEqual([H.heldNow(ask, "f").uploading, H.heldNow(ask, "f").noteUploading], [1, 2]);
  assert.equal(U.uploadsOf(ask, "f").length, 1, "the answer's slot alone");
  assert.equal(U.uploadsOf(ask, "f", "note").length, 2);
  // A new single file for the part stops only the part's own, never the comment's.
  U.startUploads(ask, "f", [pdf("contract-2.pdf")], false);
  assert.equal(U.uploadsOf(ask, "f", "note").length, 2);
  const [, shot, notes, contract2] = globalThis.__ups;
  shot.ok();
  contract2.ok();
  await flush();
  assert.deepEqual((H.heldNow(ask, "f").noteFiles ?? []).map((f) => f.id), ["att_shot.png"]);
  assert.deepEqual((H.heldNow(ask, "f").files ?? []).map((f) => f.id), ["att_contract-2.pdf"]);
  assert.deepEqual([H.heldNow(ask, "f").uploading, H.heldNow(ask, "f").noteUploading], [0, 1]);
  // One fails: it stays with why, can be tried again, and Remove takes it off.
  notes.no(new Error("The hub is busy"));
  await flush();
  const failed = U.uploadsOf(ask, "f", "note").find((u) => u.state === "failed");
  assert.ok(failed);
  assert.equal(failed.why, "The hub is busy");
  assert.equal(H.heldNow(ask, "f").noteUploading, 0, "a failed one holds nothing back");
  U.retryUpload(failed.key, true);
  assert.equal(H.heldNow(ask, "f").noteUploading, 1);
  globalThis.__ups.at(-1).ok();
  await flush();
  assert.deepEqual((H.heldNow(ask, "f").noteFiles ?? []).map((f) => f.id), ["att_shot.png", "att_notes.pdf"]);
  // Removed from the comment alone.
  U.removeFile(ask, "f", "att_shot.png", "note");
  assert.deepEqual((H.heldNow(ask, "f").noteFiles ?? []).map((f) => f.id), ["att_notes.pdf"]);
  assert.deepEqual((H.heldNow(ask, "f").files ?? []).map((f) => f.id), ["att_contract-2.pdf"]);
  // 24 at most on a comment.
  const many = Array.from({ length: 30 }, (_, i) => pdf(`m${i}.pdf`));
  assert.equal(U.startUploads(ask, "f", many, false, "note"), "Up to 24 files, so 7 weren't added.");
  U.clearNoteUploads(ask, "f");
  assert.equal(U.uploadsOf(ask, "f", "note").length, 0, "stopped, every one");
  assert.equal(H.heldNow(ask, "f").noteUploading, 0);
  H.release(ask, "f");
});

test("the comment's × puts its words, files and references away and stops what goes up; a reference settles a rewrite", async () => {
  const [N, U, H] = await loadMany(["asks/noteAttach", "asks/fileUploads", "asks/held"], STUBS);
  globalThis.__ups = [];
  const ask = "ask-note-away";
  const was = URL.revokeObjectURL;
  const created = URL.createObjectURL;
  const revoked = [];
  let made = 0;
  URL.createObjectURL = () => `blob:thumb-${++made}`;
  URL.revokeObjectURL = (u) => revoked.push(u);
  try {
    H.hold(ask, "p", { note: "See these" });
    assert.equal(N.addNoteFiles(ask, "p", [png("a.png"), png("b.png")]), "");
    globalThis.__ups.shift().ok();
    await flush();
    assert.deepEqual((H.heldNow(ask, "p").noteFiles ?? []).map((f) => [f.id, f.thumbUrl]), [["att_a.png", "blob:thumb-1"]]);
    assert.equal(N.addNoteRef(ask, "p", { kind: "outcome", id: "out_1", title: "Launch" }, "thr_asker"), "");
    assert.equal(N.addNoteRef(ask, "p", { kind: "outcome", id: "out_1", title: "Launch" }, "thr_asker"), "", "once");
    assert.equal((H.heldNow(ask, "p").noteRefs ?? []).length, 1);
    // An asker's rewrite is settled by adding or removing a reference: the member's own edit.
    H.seenRev(ask, "p", 1, null);
    H.seenRev(ask, "p", 2, null);
    assert.equal(H.heldNow(ask, "p").changed, true);
    N.removeNoteRef(ask, "p", { kind: "outcome", id: "out_1" });
    assert.equal(H.heldNow(ask, "p").changed, false);
    N.addNoteRef(ask, "p", { kind: "thread", id: "thr_9", title: "" }, "thr_asker");
    N.putNoteAway(ask, "p");
    const h = H.heldNow(ask, "p");
    assert.deepEqual([h.note, h.noteFiles, h.noteRefs, h.noteUploading], [undefined, undefined, undefined, 0]);
    assert.equal(U.uploadsOf(ask, "p", "note").length, 0, "b.png stopped on its way");
    assert.ok(revoked.includes("blob:thumb-1"), "a.png's preview let go of with it");
    assert.ok(revoked.includes("blob:thumb-2"), "b.png's too");
  } finally {
    URL.revokeObjectURL = was;
    URL.createObjectURL = created;
    H.release(ask, "p");
  }
});

test("a reference the hub would refuse on a comment is said and never taken: the asking thread, and a routine or a board post with no asking thread", async () => {
  const W = await load("asks/noteWords");
  assert.equal(W.refRefused({ kind: "thread", id: "thr_asker" }, "thr_asker"), "That's the thread that asked. Attach something else.");
  assert.equal(W.refRefused({ kind: "discussion", id: "thr_asker" }, "thr_asker"), "That's the thread that asked. Attach something else.");
  assert.equal(W.refRefused({ kind: "thread", id: "thr_other" }, "thr_asker"), "", "another thread is fine");
  assert.equal(W.refRefused({ kind: "routine", id: "rtn_1" }, "thr_asker"), "", "an asking thread reads its routines");
  assert.equal(W.refRefused({ kind: "board_post", id: "bpo_1" }, "thr_asker"), "", "and its project's board");
  assert.equal(W.refRefused({ kind: "routine", id: "rtn_1" }, null), "Routines can't go on this comment: no thread asked this.");
  assert.equal(W.refRefused({ kind: "board_post", id: "bpo_1" }, null), "Board posts can't go on this comment: no thread asked this.");
  for (const kind of ["project", "outcome", "item", "thread", "page"]) assert.equal(W.refRefused({ kind, id: "x_1" }, null), "", `${kind} with no asking thread`);

  const [N, H] = await loadMany(["asks/noteAttach", "asks/held"], STUBS);
  const ask = "ask-note-refused";
  try {
    assert.equal(N.addNoteRef(ask, "p", { kind: "thread", id: "thr_asker", title: "Announcement" }, "thr_asker"), "That's the thread that asked. Attach something else.");
    assert.equal(N.addNoteRef(ask, "p", { kind: "board_post", id: "bpo_1", title: "#12 Crops" }, null), "Board posts can't go on this comment: no thread asked this.");
    assert.equal(N.addNoteRef(ask, "p", { kind: "routine", id: "rtn_1", title: "Standup" }, null), "Routines can't go on this comment: no thread asked this.");
    assert.equal((H.heldNow(ask, "p").noteRefs ?? []).length, 0, "none taken: the answer never fails on them");
    assert.equal(N.addNoteRef(ask, "p", { kind: "board_post", id: "bpo_1", title: "#12 Crops" }, "thr_asker"), "");
    assert.deepEqual((H.heldNow(ask, "p").noteRefs ?? []).map((r) => r.id), ["bpo_1"]);
  } finally {
    H.release(ask, "p");
  }
});

test("a file going up shows itself as its preview only when it is a raster picture, never an SVG", async () => {
  const U = await load("asks/fileUploads", STUBS);
  assert.equal(U.previewsItself("image/png", 10), true);
  assert.equal(U.previewsItself("image/jpeg", U.THUMB_MOST), true);
  assert.equal(U.previewsItself("image/png", U.THUMB_MOST + 1), false, "too large to hold for a thumbnail");
  for (const mime of ["image/svg+xml", "IMAGE/SVG+XML", "image/svg+xml; charset=utf-8", "image/vnd.dxf", "Image/X-DWG", "image/dwg", "application/pdf", ""]) assert.equal(U.previewsItself(mime, 10), false, mime);
});

test("a row of Needs you: no tick while the comment's file goes up, and its own words say the comment goes", async () => {
  const R = await load("asks/rowAnswer");
  const ask = { id: "ask_row", parts: [{ id: "go", required: true, spec: { kind: "approve", action: "Ship it" } }] };
  const held = (h) => () => h;
  assert.deepEqual(R.rowAnswer(ask, held({ noteUploading: 1, noteFiles: [] })), { ok: false, why: "Uploading…" });
  const withFile = R.rowAnswer(ask, held({ noteFiles: [{ id: "att_1", name: "a.png", media_type: "image/png", size: 1 }] }));
  assert.equal(withFile.ok, true);
  assert.equal(withFile.parts[0].note, true, "files alone are a comment");
  assert.equal(withFile.own, "With your comment");
  const withRef = R.rowAnswer(ask, held({ noteRefs: [{ kind: "project", id: "prj_1", title: "Atlas" }] }));
  assert.equal(withRef.own, "With your comment", "a reference alone is too");
  assert.equal(R.rowAnswer(ask, held({})).own, "", "nothing of the member's: no words");
  // A private part takes no comment: never a tick for it whatever is held.
  const priv = { id: "ask_priv", parts: [{ id: "v", required: true, spec: { kind: "private", what: "PIN" } }] };
  assert.equal(R.rowAnswer(priv, held({ noteFiles: [{ id: "att_1" }] })).ok, false);
});

test("a dismissal refused for what its note carries says which, never the connection", async () => {
  const R = await load("asks/refusal");
  const ASK = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const said = (reason, refs = true) => R.dismissRefusal(reason, { ask: ASK, refs });
  const file = "no file `att_01ARZ3NDEKTSV4RRFFQ69G5FAV` is kept on the hub: upload it with `attachment.upload` and name the id it gives";
  assert.deepEqual(said(file), { closed: false, words: R.DISMISS_FILE_GONE() });
  assert.deepEqual(said("this hub keeps no files"), { closed: false, words: R.DISMISS_NO_FILES() });
  for (const gone of ["thread thr_01ARZ3NDEKTSV4RRFFQ69G5FAV", "project prj_01ARZ3NDEKTSV4RRFFQ69G5FAV", "ask ask_01ARZ3NDEKTSV4RRFFQ69G5FA0"]) {
    assert.deepEqual(said(`${gone} does not exist`), { closed: false, words: R.DISMISS_REF_REFUSED() }, gone);
  }
  assert.deepEqual(said("a thread is not a reference of its own"), { closed: false, words: R.DISMISS_REF_REFUSED() });
  // A note with no reference is never told one was refused, whatever row the hub names.
  for (const other of ["ask ask_01ARZ3NDEKTSV4RRFFQ69G5FA0 does not exist", "thread thr_01ARZ3NDEKTSV4RRFFQ69G5FAV does not exist"]) {
    assert.deepEqual(said(other, false), { closed: false, words: R.NOT_DISMISSED() }, other);
  }
  // The ask itself gone, or nothing the hub said: as before.
  assert.equal(said(`ask ${ASK} does not exist`).words, R.NOT_DISMISSED());
  assert.equal(said("connection lost").words, R.NOT_DISMISSED());
  for (const words of [R.DISMISS_FILE_GONE(), R.DISMISS_REF_REFUSED(), R.DISMISS_NO_FILES()]) {
    assert.ok(!/connection|_01/.test(words), words);
    assert.equal(R.faultKindOf(words), "refused");
  }
});
