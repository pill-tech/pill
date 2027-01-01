// What an answer holds while the hub decides (asks/held.ts), and when the hub's word lets go of it: `settled` with the
// row this device's copy has of the ask. No row is no word until the copy has shown the ask open: an ask opened from a
// notification or a link may not have reached the copy yet, and its refusal and picks must stay.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "./ts.mjs";

// No engine runs here: nothing is watched, and `settled` is given the rows a watch would be.
const { hold, holdFrom, heldOf, heldNow, settled, release, seenRev, onLetGo } = await load("asks/held", {
  "../sync": 'const the = () => { throw new Error("no engine in a unit test"); };',
});
const settle = () => new Promise((r) => setTimeout(r, 0));
const open = (...answered) => ({ id: "x", state: "open", parts: [{ id: "a", answer: answered.includes("a") ? { value: { kind: "yes" } } : null }, { id: "b", answer: answered.includes("b") ? { value: { kind: "no" } } : null }] });

test("no row before the copy has shown the ask open keeps what it holds", async () => {
  const ask = "ask-not-yet";
  hold(ask, "a", { why: "This is no longer there." });
  hold(ask, "b", { picked: ["opt-2"] });
  settled(ask, null);
  await settle();
  assert.equal(heldOf(ask, "a").why, "This is no longer there.", "a refusal stays");
  assert.deepEqual(heldOf(ask, "b").picked, ["opt-2"], "picks stay");
  release(ask, "a");
  release(ask, "b");
});

test("no row once the copy has shown the ask open lets go of all of it", async () => {
  const ask = "ask-seen";
  hold(ask, "a", { words: "Friday, not Monday" });
  hold(ask, "b", { why: "Pick one." });
  settled(ask, open());
  await settle();
  assert.equal(heldOf(ask, "a").words, "Friday, not Monday", "open and unanswered: kept");
  settled(ask, null);
  await settle();
  assert.deepEqual(heldOf(ask, "a"), {});
  assert.deepEqual(heldOf(ask, "b"), {});
});

test("an open row with one part answered lets go of that part alone", async () => {
  const ask = "ask-one-answered";
  hold(ask, "a", { picked: ["opt-1"], note: "go ahead" });
  hold(ask, "b", { words: "not yet", open: true });
  settled(ask, open("a"));
  await settle();
  assert.deepEqual(heldOf(ask, "a"), {}, "answered by the hub: let go");
  assert.equal(heldOf(ask, "b").words, "not yet", "still open: kept");
  assert.equal(heldOf(ask, "b").open, true);
  release(ask, "b");
});

test("a row no longer open lets go of all of it, seen open or not", async () => {
  const ask = "ask-closed";
  hold(ask, "a", { why: "Your answer was not sent. Try again." });
  settled(ask, { id: ask, state: "withdrawn", parts: [] });
  await settle();
  assert.deepEqual(heldOf(ask, "a"), {});
});

// Asks v2, slice 5b: files uploaded for a `file` part are held by the ids the hub gave them, never lost on the way
// back to the list or to the next ask, and a picture's preview (`blob:`) is revoked the moment nothing holds it.
test("files held: an edit, kept through a rewrite, and every preview revoked once nothing holds it", async () => {
  const revoked = [];
  const was = URL.revokeObjectURL;
  URL.revokeObjectURL = (u) => revoked.push(u);
  const gone = [];
  const stop = onLetGo((ask, part) => gone.push(`${ask}:${part}`));
  try {
    const ask = "ask-files";
    const a = { id: "att_a", name: "statement.pdf", media_type: "application/pdf", size: 1200 };
    const b = { id: "att_b", name: "receipt.png", media_type: "image/png", size: 800, thumbUrl: "blob:b" };
    const c = { id: "att_c", name: "scan.jpg", media_type: "image/jpeg", size: 900, thumbUrl: "blob:c" };
    // Drawn once at rev 1, then rewritten by its asker: marked changed.
    seenRev(ask, "f", 1, null);
    seenRev(ask, "f", 2, null);
    assert.equal(heldOf(ask, "f").changed, true);
    // A file landing from an upload begun before (not the member's doing now) is no edit: the change is still said.
    holdFrom(ask, "f", (h) => ({ files: [...(h.files ?? []), a] }), false);
    assert.equal(heldNow(ask, "f").changed, true, "an upload landing is not a look at the change");
    assert.equal(heldNow(ask, "f").before, 1);
    // Files the member adds or removes are an edit: the change was looked at.
    hold(ask, "f", { files: [a, b], uploading: 1 });
    assert.equal(heldOf(ask, "f").changed, false, "files added by the member are an edit: the change was looked at");
    assert.deepEqual(heldOf(ask, "f").files.map((f) => f.id), ["att_a", "att_b"]);
    // Rewritten again: what was uploaded stays, marked to be checked.
    seenRev(ask, "f", 3, null);
    assert.equal(heldOf(ask, "f").changed, true);
    assert.deepEqual(heldOf(ask, "f").files.map((f) => f.id), ["att_a", "att_b"], "a rewrite never drops uploaded files");
    assert.equal(heldOf(ask, "f").uploading, 1);
    // An upload going on does not count as an edit.
    hold(ask, "f", { uploading: 0 });
    assert.equal(heldOf(ask, "f").changed, true);
    assert.deepEqual(revoked, []);
    // One removed: its preview goes with it, the others' stay.
    hold(ask, "f", { files: [a, c] });
    assert.deepEqual(revoked, ["blob:b"]);
    // The part answered elsewhere: everything it held goes, previews too, and the uploads are told.
    settled(ask, { id: ask, state: "open", parts: [{ id: "f", answer: { value: { kind: "files", files: ["att_a", "att_c"] } } }] });
    await settle();
    assert.deepEqual(heldOf(ask, "f"), {});
    assert.deepEqual(revoked, ["blob:b", "blob:c"]);
    assert.ok(gone.includes(`${ask}:f`), gone.join());
    // Released after an answer: the same.
    hold(ask, "g", { files: [{ ...c, id: "att_d", thumbUrl: "blob:d" }] });
    release(ask, "g");
    assert.deepEqual(revoked, ["blob:b", "blob:c", "blob:d"]);
    assert.ok(gone.includes(`${ask}:g`));
  } finally {
    URL.revokeObjectURL = was;
    stop();
  }
});

// Asks v2 S5b, Step 4: an upload begun before the asker rewrote its part lands without settling the rewrite. The part
// still says it changed, and its answer still goes with the revision read before (`expect.ts`), so the hub refuses one
// made before the member looked; what the member does (pick, try again, remove) is the look. Every write reads what
// the part holds as last written, never a value the signal has not settled yet.
test("an upload landing after a rewrite keeps the rewrite said and expect_rev at the revision read before", async () => {
  const [H, U, E] = await loadMany(["asks/held", "asks/fileUploads", "asks/expect"], {
    "../sync": 'const the = () => { throw new Error("no engine in a unit test"); }; const mayCrossRelay = () => false; const isSlowRelay = () => false; const lineTakesBytes = () => false; const send = () => { throw new Error("no hub"); };',
    "../attach/format": "const plainReason = (_r, fallback) => fallback;",
    "../attach/transfer":
      'class UploadStopped extends Error {} const inTurn = (f) => f(); const uploadFile = (_send, _file, name, mime) => new Promise((ok, no) => { globalThis.__ups.push({ name, ok: () => ok({ id: `att_${name}`, name, mime }), no }); });',
  });
  globalThis.__ups = [];
  const flush = () => new Promise((r) => setTimeout(r, 0));
  const pdf = (name) => new File(["%PDF " + name], name, { type: "application/pdf" });
  const ask = "ask-rewrite-in-flight";

  // Drawn at rev 1; the member picks a file; while it goes up, the asker rewrites the part (rev 2).
  H.seenRev(ask, "f", 1, null);
  assert.equal(U.startUploads(ask, "f", [pdf("a.pdf")], true), "");
  assert.equal(H.heldNow(ask, "f").uploading, 1, "said going at once, never a stale read");
  H.seenRev(ask, "f", 2, null);
  assert.deepEqual([H.heldNow(ask, "f").changed, H.heldNow(ask, "f").before], [true, 1]);
  // It lands: in the part, the rewrite still said, the answer still going with rev 1.
  globalThis.__ups.shift().ok();
  await flush();
  assert.deepEqual((H.heldNow(ask, "f").files ?? []).map((f) => f.id), ["att_a.pdf"]);
  assert.equal(H.heldNow(ask, "f").uploading, 0);
  assert.equal(H.heldNow(ask, "f").changed, true, "the landing never settles the rewrite");
  assert.equal(H.heldNow(ask, "f").before, 1);
  assert.deepEqual(E.expectRev(ask, "f"), { expect_rev: 1 });

  // Two going at once land one after another: each reads what the other left, none lost.
  U.startUploads(ask, "g", [pdf("b.pdf"), pdf("c.pdf")], true);
  const [b, c] = globalThis.__ups.splice(0);
  c.ok();
  b.ok();
  await flush();
  assert.deepEqual((H.heldNow(ask, "g").files ?? []).map((f) => f.id).sort(), ["att_b.pdf", "att_c.pdf"]);

  // The member's own doing is the look: a new pick settles it ...
  U.startUploads(ask, "f", [pdf("d.pdf")], true);
  assert.equal(H.heldNow(ask, "f").changed, false, "a pick is an edit");
  globalThis.__ups.shift().ok();
  await flush();
  // ... as a retry and a remove do, after another rewrite.
  H.seenRev(ask, "f", 3, null);
  assert.equal(H.heldNow(ask, "f").changed, true);
  U.removeFile(ask, "f", "att_a.pdf");
  assert.deepEqual([H.heldNow(ask, "f").changed, (H.heldNow(ask, "f").files ?? []).map((f) => f.id)], [false, ["att_d.pdf"]]);
  H.seenRev(ask, "f", 4, null);
  U.startUploads(ask, "f", [pdf("e.pdf")], true);
  H.seenRev(ask, "f", 5, null);
  globalThis.__ups.shift().no(new Error("The hub is busy"));
  await flush();
  const failed = U.uploadsOf(ask, "f").find((u) => u.state === "failed");
  assert.ok(failed, "a failed upload stays");
  assert.equal(H.heldNow(ask, "f").changed, true, "a failure is no edit either");
  U.retryUpload(failed.key, true);
  assert.equal(H.heldNow(ask, "f").changed, false, "Try again is the member's own");
  U.cancelUpload(failed.key);
  H.release(ask, "f");
  H.release(ask, "g");
});

// The 24-file cap, said in words that count: one left out, several, and none room for any.
test("a part that takes several says how many files of a pick weren't added", async () => {
  const [U, H] = await loadMany(["asks/fileUploads", "asks/held"], {
    "../sync": 'const the = () => { throw new Error("no engine in a unit test"); }; const mayCrossRelay = () => false; const isSlowRelay = () => false; const lineTakesBytes = () => false; const send = () => { throw new Error("no hub"); };',
    "../attach/format": "const plainReason = (_r, fallback) => fallback;",
    "../attach/transfer": "class UploadStopped extends Error {} const inTurn = (f) => f(); const uploadFile = () => new Promise(() => {});",
  });
  const many = (n, tag) => Array.from({ length: n }, (_, i) => new File(["x"], `${tag}-${i}.pdf`, { type: "application/pdf" }));
  assert.equal(U.startUploads("ask-cap-1", "f", many(25, "a"), true), "Up to 24 files, so 1 wasn't added.");
  assert.equal(U.startUploads("ask-cap-2", "f", many(27, "b"), true), "Up to 24 files, so 3 weren't added.");
  assert.equal(U.startUploads("ask-cap-2", "f", many(1, "c"), true), "Up to 24 files. Remove one to add another.");
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(U.uploadsOf("ask-cap-2", "f").length, 24);
  assert.equal(U.startUploads("ask-cap-3", "f", many(24, "d"), true), "", "exactly the cap: all taken");
  for (const a of ["ask-cap-1", "ask-cap-2", "ask-cap-3"]) H.release(a, "f");
});

// Asks v2, residual 5 of S5b Review 2: a part rewritten while it is drawn nowhere (the member on another ask) was never
// marked, so a row of Needs you kept its tick and sent the member's pick, words or upload with the ask's revision now,
// which the hub took. What the member last read is held against the part's `updated_rev` wherever the answer is read:
// the row loses its tick and says so, and a send goes with the revision read before (`expect.ts`), so the hub refuses it.
const copyStub = (more = "") =>
  `const the = () => { if (!globalThis.__copy) throw new Error("no engine in a unit test"); return { row: (_k, id) => globalThis.__copy[id] ?? null, watchRow: () => () => undefined }; };${more}`;
const choice = (rev, ids) => ({ id: "c", required: true, updated_rev: rev, spec: { kind: "choice", question: "Which venue?", options: ids.map((id) => ({ id, label: id.toUpperCase() })) } });

test("a rewrite while the part is drawn nowhere: the row loses its tick and a send goes with the revision read before", async () => {
  const [H, E, R] = await loadMany(["asks/held", "asks/expect", "asks/rowAnswer"], { "../sync": copyStub() });
  const ask = "ask-rewritten-away";
  const rowOf = (parts, rev) => ({ id: ask, state: "open", rev, parts });
  const revOf = (row) => (p) => Number(row.parts.find((x) => x.id === p)?.updated_rev ?? 0);
  // As `NeedsYou.answerOf` reads it.
  const tick = (row) => R.rowAnswer(row, (p) => H.heldAt(ask, p, revOf(row)(p)));
  try {
    // Read on the ask at rev 1, Barn picked; a part beside it never drawn anywhere.
    let row = rowOf([choice(1, ["hall", "barn"]), { id: "d", required: true, updated_rev: 1, spec: { kind: "approve", action: "Book it" } }], 5);
    globalThis.__copy = { [ask]: row };
    H.seenRev(ask, "c", 1, ["hall", "barn"]);
    H.hold(ask, "c", { picked: ["barn"] });
    await settle();
    const before = tick(row);
    assert.deepEqual([before.ok, before.says[0], before.parts[0].mine], [true, "BARN", "pick"]);
    assert.deepEqual(E.expectRev(ask, "c"), { expect_rev: 5 }, "read as it is: the ask's revision");

    // The member moves to another ask; the asker rewrites the part (rev 7). Nothing draws it, nothing marks it.
    row = rowOf([choice(7, ["hall", "park"]), { ...row.parts[1], updated_rev: 1 }], 7);
    globalThis.__copy = { [ask]: row };
    assert.ok(!H.heldNow(ask, "c").changed, "no draw has marked it");
    assert.deepEqual([H.heldAt(ask, "c", 7).changed, H.heldAt(ask, "c", 7).before], [true, 1], "read against the part's own revision");
    assert.deepEqual(tick(row), { ok: false, why: R.REWRITTEN_ROW() }, "no tick: the pick was made on words since rewritten");
    assert.equal(R.REWRITTEN_ROW(), "Check your answer");
    assert.deepEqual(E.expectRev(ask, "c"), { expect_rev: 1 }, "a send never goes with a revision not seen: the hub refuses it");
    assert.deepEqual(E.expectRev(ask, "d"), { expect_rev: 7 }, "a part not rewritten goes as it is");

    // The row drawn marks it, as the part's own draw would: the stale pick dropped, the revision read before kept.
    H.rowRewrites(row);
    await settle();
    assert.deepEqual([H.heldNow(ask, "c").changed, H.heldNow(ask, "c").before, H.heldNow(ask, "c").picked], [true, 1, []]);
    H.rowRewrites(row);
    await settle();
    assert.equal(H.heldNow(ask, "c").before, 1, "drawn again: still the revision read before");
    assert.deepEqual(tick(row), { ok: false, why: R.REWRITTEN_ROW() });
    assert.deepEqual(E.expectRev(ask, "c"), { expect_rev: 1 });

    // Refused as rewritten (`sendRow`): the refusal, said on the part, is the look. The next answer goes as it is now.
    H.refusedAsRewritten(ask, "c", "This part was just rewritten. Check it, then answer again.");
    await settle();
    assert.equal(H.heldAt(ask, "c", 7).changed, false);
    assert.deepEqual(E.expectRev(ask, "c"), { expect_rev: 7 });

    // A part never read anywhere: a row's draw is not a read of it, so its answer changing in place is the row's own
    // (asks-v2-focus: the press guard), never marked as rewritten.
    row = rowOf([choice(7, ["hall", "park"]), { ...row.parts[1], updated_rev: 9 }], 9);
    globalThis.__copy = { [ask]: row };
    H.rowRewrites(row);
    await settle();
    assert.equal(H.heldAt(ask, "d", 9).changed, undefined);
    assert.deepEqual(E.expectRev(ask, "d"), { expect_rev: 9 });
    H.rowRewrites(rowOf([choice(7, ["hall", "park"]), { ...row.parts[1], updated_rev: 11 }], 11));
    assert.equal(H.heldNow(ask, "d").changed, undefined, "still never read: nothing to mark");
  } finally {
    H.release(ask, "c");
    H.release(ask, "d");
    delete globalThis.__copy;
  }
});

test("a file part rewritten while drawn nowhere and its upload going: landed, the row has no tick and a send is refused", async () => {
  const [H, U, E, R] = await loadMany(["asks/held", "asks/fileUploads", "asks/expect", "asks/rowAnswer"], {
    "../sync": copyStub(' const mayCrossRelay = () => false; const isSlowRelay = () => false; const lineTakesBytes = () => false; const send = () => { throw new Error("no hub"); };'),
    "../attach/format": "const plainReason = (_r, fallback) => fallback;",
    "../attach/transfer":
      'class UploadStopped extends Error {} const inTurn = (f) => f(); const uploadFile = (_send, _file, name, mime) => new Promise((ok, no) => { globalThis.__ups.push({ name, ok: () => ok({ id: `att_${name}`, name, mime }), no }); });',
  });
  globalThis.__ups = [];
  const flush = () => new Promise((r) => setTimeout(r, 0));
  const ask = "ask-file-rewritten-away";
  const filePart = (rev) => ({ id: "f", required: true, updated_rev: rev, spec: { kind: "file", question: "Upload the seating plan", accept: [".pdf"] } });
  const rowOf = (rev) => ({ id: ask, state: "open", rev, parts: [filePart(rev)] });
  const tick = (row) => R.rowAnswer(row, (p) => H.heldAt(ask, p, Number(row.parts.find((x) => x.id === p)?.updated_rev ?? 0)));
  try {
    // Read at rev 1; a file picked; the member steps to another ask while it goes up.
    globalThis.__copy = { [ask]: rowOf(1) };
    H.seenRev(ask, "f", 1, null);
    assert.equal(U.startUploads(ask, "f", [new File(["%PDF seating"], "seating.pdf", { type: "application/pdf" })], true), "");
    await flush();
    assert.deepEqual(tick(rowOf(1)), { ok: false, why: "Uploading…" });
    // The asker rewrites it (rev 4) while it is drawn nowhere; then the upload lands.
    globalThis.__copy = { [ask]: rowOf(4) };
    globalThis.__ups.shift().ok();
    await flush();
    assert.deepEqual([(H.heldNow(ask, "f").files ?? []).map((f) => f.id), H.heldNow(ask, "f").uploading], [["att_seating.pdf"], 0]);
    assert.deepEqual(tick(rowOf(4)), { ok: false, why: R.REWRITTEN_ROW() }, "never \"Your upload\" ticked on words not read");
    assert.deepEqual(E.expectRev(ask, "f"), { expect_rev: 1 });
    // The row drawn: marked, the file kept for when the member looks.
    H.rowRewrites(rowOf(4));
    await flush();
    assert.deepEqual([H.heldNow(ask, "f").changed, H.heldNow(ask, "f").before, (H.heldNow(ask, "f").files ?? []).length], [true, 1, 1]);
    // Looked at on the ask and dismissed: the row ticks the upload again, sent as the part is now.
    H.hold(ask, "f", { changed: false });
    await flush();
    const again = tick(rowOf(4));
    assert.deepEqual([again.ok, again.parts[0].mine], [true, "file"]);
    assert.deepEqual(E.expectRev(ask, "f"), { expect_rev: 4 });
  } finally {
    H.release(ask, "f");
    delete globalThis.__copy;
  }
});

// Asks v2, residual 5 Step 4: a refusal as rewritten, a Dismiss and Show changes each count the part as read, whether
// or not a draw marked the rewrite first, so a second answer never goes with the revision refused (the Save loop of a
// private value answered on the ask's own screen, which no draw there had marked).
test("refused as rewritten, a part read at 0 and rewritten to 5 unseen answers next at 5: never refused twice", async () => {
  const [H, E] = await loadMany(["asks/held", "asks/expect"], { "../sync": copyStub() });
  const ask = "ask-refused-loop";
  const part = (rev) => ({ id: "s", required: true, updated_rev: rev, spec: { kind: "secret", name: "API_KEY" } });
  try {
    globalThis.__copy = { [ask]: { id: ask, state: "open", rev: 0, parts: [part(0)] } };
    H.seenRev(ask, "s", 0, null);
    // Rewritten while drawn nowhere: the copy has it at 5, nothing marked it.
    globalThis.__copy = { [ask]: { id: ask, state: "open", rev: 5, parts: [part(5)] } };
    assert.deepEqual(E.expectRev(ask, "s"), { expect_rev: 0 }, "a Save before looking goes with the revision read");
    H.refusedAsRewritten(ask, "s", "This part was just rewritten. Check it, then answer again.");
    await settle();
    assert.equal(H.unseenSince(ask, "s", 5), undefined, "the refusal is the look");
    assert.ok(E.expectRev(ask, "s").expect_rev >= 5, "the next Save goes with the revision drawn now");
    assert.deepEqual([H.heldNow(ask, "s").changed, H.heldNow(ask, "s").before], [false, undefined]);
  } finally {
    H.release(ask, "s");
    delete globalThis.__copy;
  }
});

test("dismissed (or Show changes) before any draw marked the rewrite: the part counts as read and answers as it is", async () => {
  const [H, E] = await loadMany(["asks/held", "asks/expect"], { "../sync": copyStub() });
  const ask = "ask-dismiss-first";
  const part = (rev) => ({ id: "s", required: true, updated_rev: rev, spec: { kind: "secret", name: "API_KEY" } });
  try {
    globalThis.__copy = { [ask]: { id: ask, state: "open", rev: 5, parts: [part(5)] } };
    H.seenRev(ask, "s", 0, null);
    // Said changed (a row drew it), then Dismiss pressed: no revision given, the copy's counts.
    H.rowRewrites(globalThis.__copy[ask]);
    await settle();
    assert.deepEqual([H.heldNow(ask, "s").changed, H.heldNow(ask, "s").before], [true, 0]);
    H.dismissChanged(ask, "s");
    await settle();
    assert.deepEqual([H.heldNow(ask, "s").changed, H.heldNow(ask, "s").before], [false, undefined]);
    assert.ok(E.expectRev(ask, "s").expect_rev >= 5, "dismissed: answered as it is now");

    // Rewritten again (7) while drawn nowhere and never marked: dismissed at the revision drawn (7) all the same.
    globalThis.__copy = { [ask]: { id: ask, state: "open", rev: 7, parts: [part(7)] } };
    assert.deepEqual(E.expectRev(ask, "s"), { expect_rev: 5 });
    H.dismissChanged(ask, "s", 7);
    await settle();
    assert.deepEqual(E.expectRev(ask, "s"), { expect_rev: 7 });
    // A revision drawn older than the copy counts only as far as it was drawn: words not shown are never read.
    globalThis.__copy = { [ask]: { id: ask, state: "open", rev: 9, parts: [part(9)] } };
    H.dismissChanged(ask, "s", 7);
    assert.deepEqual(E.expectRev(ask, "s"), { expect_rev: 7 });
    // A part never read anywhere: nothing to count.
    H.dismissChanged(ask, "never-read");
    assert.equal(H.unseenSince(ask, "never-read", 9), undefined);
    assert.deepEqual(H.heldNow(ask, "never-read"), {});
  } finally {
    H.release(ask, "s");
    delete globalThis.__copy;
  }
});

// A row's tick sent as a rewrite lands (keyboard `A`, a folded row, a render not yet caught up): `sendRow` weighs the
// plan against the copy as it is now and sends nothing on a part rewritten unseen; the rewrite is marked, so the ask
// opens with it said.
test("a row's send on a part rewritten unseen goes nowhere and marks the rewrite; looked at, it goes as it is", async () => {
  const [H, S] = await loadMany(["asks/held", "asks/sendRow"], {
    "../sync": copyStub(" const send = (cmd, body) => { globalThis.__sent.push([cmd, body]); return Promise.resolve({ ok: true, output: {} }); };"),
    "./answerSend": "const answered = async () => null; const joinNotes = (_a, _p, value) => ({ value });",
    "./Draft": "const sendDraft = async () => true;",
    "./askNotes": "const clearAskNotes = () => {};",
    "./ShownOnce": "const withOnce = (x) => x;",
    "./askRow": "const answering = (_ids, p) => ({ answer: p });",
    "./setupPush": "const otherAnswer = () => {};",
  });
  globalThis.__sent = [];
  const ask = "ask-row-stale";
  const rowOf = (rev, ids) => ({ id: ask, state: "open", rev, parts: [choice(rev, ids)] });
  const plan = (row) => [{ part: row.parts[0], says: ["BARN"], step: { how: "answer", value: { kind: "choice", picked: ["barn"] } }, mine: "pick" }];
  try {
    globalThis.__copy = { [ask]: rowOf(1, ["hall", "barn"]) };
    H.seenRev(ask, "c", 1, ["hall", "barn"]);
    H.hold(ask, "c", { picked: ["barn"] });
    const planned = plan(globalThis.__copy[ask]);
    // The plan was made at rev 1; the asker rewrites the part (rev 4) before the send runs.
    globalThis.__copy = { [ask]: rowOf(4, ["hall", "park"]) };
    assert.ok(S.unseenRewriteOf(ask, planned), "weighed against the copy now");
    const res = await S.sendRow(ask, planned);
    assert.deepEqual(res, { ok: false, taken: [] });
    assert.equal(globalThis.__sent.length, 0, "nothing on the wire");
    await settle();
    assert.deepEqual([H.heldNow(ask, "c").changed, H.heldNow(ask, "c").before, H.heldNow(ask, "c").picked], [true, 1, []], "marked for the ask to say");

    // Sent again while still said changed: still nothing goes.
    assert.deepEqual(await S.sendRow(ask, planned), { ok: false, taken: [] });
    assert.equal(globalThis.__sent.length, 0);

    // Looked at (dismissed at the revision drawn): the next send goes, with the revision read now.
    H.dismissChanged(ask, "c", 4);
    await settle();
    assert.equal(S.unseenRewriteOf(ask, plan(globalThis.__copy[ask])), null);
    const ok = await S.sendRow(ask, plan(globalThis.__copy[ask]));
    assert.deepEqual(ok, { ok: true, taken: [{ ask, part: "c" }] });
    assert.equal(globalThis.__sent.length, 1);
    assert.equal(globalThis.__sent[0][0], "ask.answer_many");
    assert.equal(globalThis.__sent[0][1].answers[0].expect_rev, 4);
  } finally {
    H.release(ask, "c");
    delete globalThis.__copy;
    delete globalThis.__sent;
  }
});
