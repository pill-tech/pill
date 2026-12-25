// Wave E2 (waves/active #50320): a deliverable's notes change at once (0ms), ahead of the hub. Add note, a draft's edit
// and Discard, Resolve and Reopen, and Send updates to thread are drawn before the hub answers, taken back if it
// refuses, and kept drawn until a read shows them, so a read asked before the change landed never draws the old state
// back (`notesModel.ts::NoteOp`). The pure parts run here with no page; the wiring that needs one is read from its
// source (the page itself: deliverables-optimistic-notes-browser.test.mjs). Also UX-37(3): a Home row's preview drops
// a Markdown table's pipes and separator rows, one cut short too (`entityMeta.ts::cleanWords`).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const flat = (f) => code(read(f)).replace(/\s+/g, "");
const has = (f, c, why) => assert.ok(flat(f).includes(c.replace(/\s+/g, "")), `${f}: ${why ?? c}`);

const M = await load("deliverables/notes/notesModel");
const ME = { kind: "member", member: "mem_1" };
const AGENT = { kind: "thread", thread: "thr_a" };
const note = (id, over = {}) => ({ id, deliverable: "del_1", revision: "rev_1", selector: { kind: "whole" }, body: "b", author: ME, status: "open", batch_state: "draft", remap_state: "exact", created_at: 1, updated_at: 1, rev: 1, created_rev: 1, ...over });
const ids = (notes) => notes.map((n) => n.id);

describe("drawn ahead of the hub: the model", () => {
  test("Add note: an opt:dnt: draft in Ready to send at once, its mark and what it carries with it", () => {
    const d = M.optimisticDraft({
      id: `${M.OPTIMISTIC_NOTE}x-1`,
      deliverable: "del_1",
      revision: "rev_1",
      selector: { kind: "cells", sheet_name: "S", range: "B3" },
      body: "Check",
      author: ME,
      voice: true,
      carried: { files: ["att_1", "att_1"], refs: [{ kind: "item", id: "itm_1" }] },
      shown: { stored: [{ id: "att_1", name: "shot.png", mime: "image/png", size: 10 }], refs: [{ kind: "item", id: "itm_1", title: "Fix drag" }] },
      at: 5,
    });
    assert.equal(M.isOptimisticNote(d.id), true);
    assert.equal(d.batch_state, "draft");
    assert.equal(d.voice, true, "its Dictated mark");
    assert.deepEqual(d.files, ["att_1"], "each file once");
    assert.deepEqual(d.stored, [{ id: "att_1", name: "shot.png", mime: "image/png", size: 10 }], "drawn as it is (NoteSaved)");
    assert.deepEqual(d.refs, [{ kind: "item", id: "itm_1", title: "Fix drag" }], "by its title");
    const typed = M.optimisticDraft({ id: "opt:dnt:2", deliverable: "del_1", revision: "rev_1", selector: { kind: "whole" }, body: "Typed", author: ME, at: 5 });
    assert.equal("voice" in typed || "files" in typed || "refs" in typed, false, "typed and carrying nothing: none of them");

    const ops = [{ kind: "add", key: 1, note: d }];
    const shown = M.applyNoteOps([note("dnt_old", { batch_state: "sent", sent_at: 1 })], ops);
    const p = M.partitionNotes(shown, ME);
    assert.deepEqual(ids(p.drafts), [d.id], "Ready to send");
    assert.equal(p.open.length + p.drafts.length, 2, "the Notes count");
    assert.equal(M.traySummary(p.drafts.length), "1 note", "the tray");
    assert.equal(M.markerNumbers(p).get(d.id), 2, "its marker on the canvas");
  });

  test("a draft named by the hub follows it: its changes, then the read that has it", () => {
    // The hub's own answer (`record/src/reduce/deliverable.rs::note_out`), first.
    const hub = { kind: "deliverable", deliverable: { op: "note", note: "dnt_9", deliverable: "del_1", status: "open", batch_state: "draft", remap_state: "exact" } };
    assert.equal(M.createdNoteId(hub), "dnt_9");
    assert.equal(M.createdNoteId({ kind: "deliverable", deliverable: { op: "note", note: "opt:dnt:1" } }), null, "never its own stand-in");
    assert.equal(M.createdNoteId({ kind: "deliverable", deliverable: "del_1" }), null, "a file's id is never a note's");
    // A local sink's answers (an ask's or a thread's), kept.
    assert.equal(M.createdNoteId({ kind: "created", row: { kind: "deliverable_note", id: "dnt_9" } }), "dnt_9");
    assert.equal(M.createdNoteId({ note: { id: "dnt_8" } }), "dnt_8");
    assert.equal(M.createdNoteId({ id: "dnt_7" }), "dnt_7");
    assert.equal(M.createdNoteId({}), null);
    assert.equal(M.createdNoteId(null), null);
    assert.equal(M.createdNoteId({ row: { id: "opt:dnt:1" } }), null, "never its own stand-in");
    const d = note("opt:dnt:1", { body: "First" });
    let ops = [
      { kind: "add", key: 1, note: d },
      { kind: "patch", key: 2, note: d.id, fields: { body: "First, edited" } },
    ];
    ops = M.renameNoteOps(ops, d.id, "dnt_9");
    assert.equal(ops[0].real, "dnt_9");
    assert.equal(ops[1].note, "dnt_9");
    const drawn = M.applyNoteOps([], ops);
    assert.deepEqual(drawn.map((n) => [n.id, n.body]), [["dnt_9", "First, edited"]], "drawn by its own id, edited");
    // The hub took the add: until a read has dnt_9 it stays; then it goes, and the edit (not taken yet) stays.
    ops = ops.map((o) => (o.key === 1 ? { ...o, settled: 10 } : o));
    assert.equal(M.pendingNoteOps([], ops, 11).length, 2, "no read has it yet");
    const left = M.pendingNoteOps([note("dnt_9", { body: "First" })], ops, 11);
    assert.deepEqual(left.map((o) => o.key), [2]);
    assert.deepEqual(M.applyNoteOps([note("dnt_9", { body: "First" })], left).map((n) => n.body), ["First, edited"]);
  });

  test("a hub that named no draft: the read that has its words, author and place ends it", () => {
    const d = note("opt:dnt:1", { body: "Words", selector: { kind: "cells", sheet_name: "S", range: "A1" } });
    const ops = [{ kind: "add", key: 1, note: d, settled: 1 }];
    assert.equal(M.pendingNoteOps([note("dnt_x", { body: "Words" })], ops, 2).length, 1, "another place: not it");
    assert.equal(M.pendingNoteOps([note("dnt_x", { body: "Words", selector: { kind: "cells", sheet_name: "S", range: "A1" } })], ops, 2).length, 0);
  });

  test("the hub trims a note's words: a dictated draft's trailing space or newline never leaves a ghost beside it", () => {
    const at = { selector: { kind: "cells", sheet_name: "S", range: "A1" } };
    const d = M.optimisticDraft({ id: "opt:dnt:1", deliverable: "del_1", revision: "rev_1", body: "Check the totals \n", author: ME, voice: true, at: 1, ...at });
    assert.equal(d.body, "Check the totals", "drawn as the hub will keep it");
    // Even a stand-in drawn untrimmed: the read of the trimmed words ends it, unnamed or named.
    const raw = note("opt:dnt:2", { body: "Spoken words  ", ...at });
    const read = [note("dnt_x", { body: "Spoken words", ...at })];
    assert.equal(M.readShows(read, { kind: "add", key: 1, note: raw }), true);
    assert.equal(M.pendingNoteOps(read, [{ kind: "add", key: 1, note: raw, settled: 1 }], 2).length, 0, "no 10s ghost");
    const kept = [note("dnt_y", { body: "Check the totals", ...at })];
    assert.deepEqual(ids(M.applyNoteOps(kept, M.pendingNoteOps(kept, [{ kind: "add", key: 1, note: d, settled: 1 }], 2))), ["dnt_y"], "drawn once");
    // An edit's words, trimmed by the hub too.
    assert.equal(M.readShows([note("dnt_1", { body: "Edited" })], { kind: "patch", key: 2, note: "dnt_1", fields: { body: "Edited\n" } }), true);
    assert.equal(M.readShows([note("dnt_1", { body: "Edited" })], { kind: "patch", key: 2, note: "dnt_1", fields: { body: "Edited again" } }), false);
  });

  test("a read that beat the batch's answer shows the reply already: drawn once, never twice", () => {
    const s = note("dnt_s", { batch_state: "sent", sent_at: 1, author: AGENT, replies: [{ author: AGENT, body: "Done", at: 1 }] });
    const op = { kind: "replies", key: 1, note: "dnt_s", had: 1, replies: [{ author: ME, body: "Thanks", at: 5 }] };
    assert.deepEqual(M.applyNoteOps([s], [op])[0].replies.map((r) => r.body), ["Done", "Thanks"], "drawn ahead");
    const read = { ...s, replies: [...s.replies, { author: ME, body: "Thanks", at: 6 }] };
    const drawn = M.applyNoteOps([read], [op])[0];
    assert.deepEqual(drawn.replies.map((r) => r.body), ["Done", "Thanks"], "the read's own, once");
    assert.equal(drawn.reply_count ?? drawn.replies.length, 2);
    // Only its count (more than 10 notes): counted once too.
    assert.equal(M.applyNoteOps([{ ...s, replies: undefined, reply_count: 2 }], [op])[0].reply_count, 2);
  });

  test("a stale read never draws the old state back: a change the hub took stays until a read shows it", () => {
    const n = note("dnt_1", { batch_state: "sent", status: "open" });
    let ops = [{ kind: "patch", key: 1, note: "dnt_1", fields: M.statusPatch("resolved", ME, 50) }];
    // On its way: drawn resolved, whatever is read.
    let p = M.partitionNotes(M.applyNoteOps([n], ops), ME);
    assert.deepEqual([p.open.length, p.resolved.length], [0, 1], "Open 0 · Resolved 1 at once");
    assert.equal(p.resolved[0].resolved_at, 50);
    assert.deepEqual(p.resolved[0].resolved_by, ME);
    assert.equal(M.noteThreadStatus(p.resolved[0]).words, "Resolved by you", "its token");
    // Taken; a read asked before it landed (still open) arrives: still drawn resolved.
    ops = ops.map((o) => ({ ...o, settled: 100 }));
    assert.equal(M.pendingNoteOps([n], ops, 200).length, 1, "the stale read keeps it");
    p = M.partitionNotes(M.applyNoteOps([n], M.pendingNoteOps([n], ops, 200)), ME);
    assert.equal(p.resolved.length, 1, "no flicker back to Open");
    // The read after it: resolved. It goes.
    assert.equal(M.pendingNoteOps([{ ...n, status: "resolved" }], ops, 300).length, 0);
    // A read that never comes to show it (someone reopened it since): it goes NOTE_OPS_KEEP_MS after it was taken.
    assert.equal(M.pendingNoteOps([n], ops, 100 + M.NOTE_OPS_KEEP_MS - 1).length, 1);
    assert.equal(M.pendingNoteOps([n], ops, 100 + M.NOTE_OPS_KEEP_MS).length, 0);
    // Not taken yet: never dropped, however old.
    assert.equal(M.pendingNoteOps([{ ...n, status: "resolved" }], [{ ...ops[0], settled: undefined }], 1e12).length, 1);
    // A change on a note that is nowhere (deleted) goes once taken.
    assert.equal(M.pendingNoteOps([], ops, 101).length, 0);
  });

  test("Reopen: open, with no one's resolve left on it; the newest press wins over an older one a read shows later", () => {
    const n = note("dnt_1", { batch_state: "sent", status: "resolved", resolved_at: 3, resolved_by: AGENT });
    const reopen = M.statusPatch("open", ME, 9);
    const drawn = M.applyNoteOps([n], [{ kind: "patch", key: 1, note: "dnt_1", fields: reopen }])[0];
    assert.equal(drawn.status, "open");
    assert.equal("resolved_at" in drawn || "resolved_by" in drawn, false, "taken off, not left beside Open");
    assert.equal(M.noteThreadStatus(drawn).kind, "open");
    // Resolve, then Reopen at once: the first press loses its status to the second.
    let ops = [{ kind: "patch", key: 1, note: "dnt_1", fields: M.statusPatch("resolved", ME, 1) }];
    ops = [...M.supersedeNoteOps(ops, "dnt_1", reopen), { kind: "patch", key: 2, note: "dnt_1", fields: reopen }];
    assert.deepEqual(Object.keys(ops[0].fields), [], "the older press keeps no status");
    // Reopen taken and read back; the resolve, taken too, never draws resolved over it.
    ops = ops.map((o) => ({ ...o, settled: 5 }));
    const open = { ...n, status: "open", resolved_at: undefined, resolved_by: undefined };
    assert.equal(M.applyNoteOps([open], M.pendingNoteOps([open], ops, 6))[0].status, "open");
    // Other fields on the same note are left alone.
    const edit = [{ kind: "patch", key: 3, note: "dnt_1", fields: { body: "x" } }];
    assert.deepEqual(M.supersedeNoteOps(edit, "dnt_1", reopen), edit);
  });

  test("a draft's edit: its words, its mark and what it carries at once; the read with them ends it", () => {
    const d = note("dnt_1", { body: "Old", voice: true, files: ["att_1"], stored: [{ id: "att_1", name: "a.png", mime: "image/png", size: 1 }] });
    const fields = { body: "New", voice: undefined, ...M.shownCarried({ files: [] }, null, d) };
    const ops = [{ kind: "patch", key: 1, note: "dnt_1", fields }];
    const e = M.applyNoteOps([d], ops)[0];
    assert.equal(e.body, "New");
    assert.equal("voice" in e, false, "rewritten by hand: the mark goes");
    assert.deepEqual([e.files, e.stored], [[], []], "the last file taken off");
    const taken = ops.map((o) => ({ ...o, settled: 1 }));
    assert.equal(M.pendingNoteOps([d], taken, 2).length, 1, "the old words read: kept");
    assert.equal(M.pendingNoteOps([{ ...d, body: "New", voice: undefined, files: [] }], taken, 2).length, 0, "read back: gone");
    // A file kept on the draft keeps what it is; a new one is drawn as the field held it.
    const more = M.shownCarried({ files: ["att_1", "att_2"] }, { stored: [{ id: "att_2", name: "b.pdf", mime: "application/pdf", size: 2 }] }, d);
    assert.deepEqual(more.stored.map((s) => s.name), ["a.png", "b.pdf"]);
    assert.deepEqual(M.shownCarried(undefined, null, d), {}, "left out: as it was");
  });

  test("Send: drafts are sent notes in Open at once, each reply in its note's thread, a resolved note it reopens open", () => {
    const d1 = note("dnt_1", { created_at: 1 });
    const d2 = note("opt:dnt:2", { body: "Second", created_at: 2 });
    const s = note("dnt_s", { batch_state: "sent", sent_at: 1, status: "resolved", author: AGENT, replies: [{ author: AGENT, body: "Done", at: 1 }] });
    const at = 70;
    const r = { note: "dnt_s", body: "", voice: true, reopen: true, files: ["att_3"], refs: [{ kind: "thread", id: "thr_b" }] };
    const reply = M.optimisticReply(r, ME, at, { stored: [{ id: "att_3", name: "c.png", mime: "image/png", size: 3 }], refs: [{ kind: "thread", id: "thr_b", title: "Budget" }] });
    assert.deepEqual(reply, { author: ME, body: "", at, voice: true, files: ["att_3"], stored: [{ id: "att_3", name: "c.png", mime: "image/png", size: 3 }], refs: [{ kind: "thread", id: "thr_b", title: "Budget" }] });
    const ops = [
      { kind: "add", key: 1, note: d2 },
      { kind: "patch", key: 2, note: "dnt_1", fields: { batch_state: "sent", sent_at: at } },
      { kind: "patch", key: 3, note: d2.id, fields: { batch_state: "sent", sent_at: at } },
      { kind: "replies", key: 4, note: "dnt_s", had: M.replyCountOf(s), replies: [reply] },
      { kind: "patch", key: 5, note: "dnt_s", fields: M.statusPatch("open", ME, at) },
    ];
    // A read still calling dnt_1 a draft, and `sent` holding it (hidden until a read shows it sent): drawn sent.
    const drawn = M.liveNotes(M.applyNoteOps([d1, s], ops), new Set(), new Set(["dnt_1"]));
    const p = M.partitionNotes(drawn, ME);
    assert.deepEqual(p.drafts, [], "the tray empties: nothing waits");
    assert.deepEqual(ids(p.open), ["dnt_s", "dnt_1", d2.id], "in Open, never a blank gap");
    assert.deepEqual(p.resolved, [], "reopened");
    const sn = p.open.find((n) => n.id === "dnt_s");
    assert.deepEqual(sn.replies.map((x) => x.body), ["Done", ""], "the reply in its thread");
    assert.equal(sn.reply_count, 2);
    assert.equal(M.noteRow(sn, M.markerNumbers(p)).replies, 2);
    assert.equal(M.traySummary(p.drafts.length, 0, "edit", 0), "", "the tray folds away");
    // A read of the note with only its own reply count (more than 10 notes) counts the reply in.
    const counted = M.applyNoteOps([{ ...s, replies: undefined, reply_count: 1 }], [ops[3]])[0];
    assert.equal(counted.reply_count, 2);
    // Read back with both replies: the reply drawn ahead goes.
    const taken = ops.map((o) => ({ ...o, settled: 80 }));
    const back = { ...s, status: "open", replies: [...s.replies, { author: ME, body: "", at: 75 }] };
    assert.deepEqual(M.pendingNoteOps([{ ...d1, batch_state: "sent" }, back], taken, 81).map((o) => o.key), [1, 3], "the stand-in, never named, stays");
  });

  test("refused: dropping what was drawn gives the read back as it was", () => {
    const d = note("dnt_1");
    const keyed = [{ kind: "patch", key: 9, note: "dnt_1", fields: { batch_state: "sent", sent_at: 1 } }];
    const back = keyed.filter((o) => o.key !== 9);
    assert.deepEqual(M.applyNoteOps([d], back), [d]);
    const read = [d];
    assert.equal(M.applyNoteOps(read, []), read, "nothing drawn: the read itself");
  });
});

describe("the reply queue is kept as it was (replyKey, ReservedReplies)", () => {
  test("a batch's replies are taken for one send; refused they wait again, taken they leave unless written again", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("del_q", "dnt_1", "First", true, true, { files: ["att_1"], stored: [{ id: "att_1", name: "a", mime: "image/png", size: 1 }], refs: [] });
    Q.queueReply("del_q", "dnt_2", "Second");
    const r = Q.takeBatchReplies("del_q");
    assert.deepEqual(r.replies, [{ note: "dnt_1", body: "First", voice: true, reopen: true, files: ["att_1"] }, { note: "dnt_2", body: "Second" }]);
    assert.deepEqual(Q.batchReplies("del_q"), [], "on their way: a second send never takes them");
    r.done(false);
    assert.deepEqual([...Q.queuedReplies("del_q").keys()], ["dnt_1", "dnt_2"], "refused: both wait");
    const again = Q.takeBatchReplies("del_q");
    Q.queueReply("del_q", "dnt_2", "Second, rewritten");
    again.done(true);
    assert.deepEqual([...Q.queuedReplies("del_q").entries()], [["dnt_2", "Second, rewritten"]], "the one written again waits");
    Q.clearReplies("del_q");
  });

  const ATT = { files: ["att_1"], stored: [{ id: "att_1", name: "a.png", mime: "image/png", size: 1 }], refs: [{ kind: "item", id: "itm_1", title: "Fix drag" }] };
  const all = (Q) => ({ words: [...Q.queuedReplies("del_n")], spoken: [...Q.spokenReplies("del_n")], reopen: [...Q.reopenReplies("del_n")], attached: [...Q.queuedAttached("del_n")] });

  test("renameQueuedReply: the hub named the note, and its waiting reply follows whole, in its place", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("del_n", "opt:dnt:1", "First", true, true, ATT);
    Q.queueReply("del_n", "dnt_2", "Second");
    Q.renameQueuedReply("del_n", "opt:dnt:1", "dnt_1");
    assert.deepEqual(all(Q), { words: [["dnt_1", "First"], ["dnt_2", "Second"]], spoken: ["dnt_1"], reopen: ["dnt_1"], attached: [["dnt_1", ATT]] });
    // It goes as it would have: by the hub's id, with all it carries.
    assert.deepEqual(Q.batchReplies("del_n")[0], { note: "dnt_1", body: "First", voice: true, reopen: true, files: ["att_1"], refs: [{ kind: "item", id: "itm_1" }] });
    const before = all(Q);
    Q.renameQueuedReply("del_n", "opt:dnt:9", "dnt_9");
    Q.renameQueuedReply("del_n", "dnt_1", "dnt_1");
    Q.renameQueuedReply("del_other", "opt:dnt:1", "dnt_1");
    assert.deepEqual(all(Q), before, "nothing waiting on it, itself, another file: as it was");
    Q.clearReplies("del_n");
  });

  test("renameQueuedReply never writes over a reply already waiting on the note: not its words, its marks or its files", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("del_n", "dnt_1", "Newer");
    Q.queueReply("del_n", "opt:dnt:1", "Older", true, true, ATT);
    Q.renameQueuedReply("del_n", "opt:dnt:1", "dnt_1");
    assert.deepEqual(all(Q), { words: [["dnt_1", "Newer"]], spoken: [], reopen: [], attached: [] });
    Q.clearReplies("del_n");
  });

  test("no sender takes a reply on a note the hub has not named: it waits, and goes once it is", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("del_n", "opt:dnt:1", "Early");
    // The tray, an ask's answer and Start thread all take them here.
    const r = Q.takeBatchReplies("del_n");
    assert.deepEqual(r.replies, []);
    r.done(true);
    assert.deepEqual([...Q.queuedReplies("del_n").keys()], ["opt:dnt:1"], "still waiting");
    Q.renameQueuedReply("del_n", "opt:dnt:1", "dnt_1");
    assert.deepEqual(Q.takeBatchReplies("del_n").replies, [{ note: "dnt_1", body: "Early" }]);
    Q.clearReplies("del_n");
  });

  test("keep: a reply not for this send after all waits for the next, however this one ends", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("del_k", "dnt_1", "On a draft");
    Q.queueReply("del_k", "dnt_2", "On a sent note");
    const r = Q.takeBatchReplies("del_k");
    r.keep("dnt_1");
    r.keep("dnt_none");
    assert.deepEqual(r.replies.map((x) => x.note), ["dnt_2"]);
    r.done(true);
    assert.deepEqual([...Q.queuedReplies("del_k").keys()], ["dnt_1"]);
    assert.deepEqual(Q.takeBatchReplies("del_k").replies.map((x) => x.note), ["dnt_1"], "free for the next send");
    Q.clearReplies("del_k");
  });
});

describe("the wiring (source)", () => {
  const surf = "deliverables/DeliverableSurface.tsx";
  const overlay = "deliverables/notes/NotesOverlay.tsx";
  const tray = "deliverables/notes/PendingTray.tsx";
  test("every change is drawn before the command is sent, and taken back when it is refused", () => {
    const s = code(read(surf));
    // The read with what is drawn ahead over it, or as it is; `sent` never hides a draft drawn as sent.
    has(surf, "const live = createMemo(() => (ops().length ? liveNotes(applyNoteOps(props.notes, ops()), gone(), sent()) : liveNotes(props.notes, gone(), sent())));");
    // A change the hub took goes once a read shows it (or NOTE_OPS_KEEP_MS on): the stale-read guard.
    // Over what was last written (`opsNow`), never the signal's older value: a change drawn since is never lost.
    assert.match(s, /createEffect\(\s*\(\) => \[props\.notes, ops\(\), opClock\(\)\] as const,\s*\(\[notes\]\) => \{\s*const now = Date\.now\(\);\s*const list = opsNow;\s*const left = list\.length \? pendingNoteOps\(notes, list, now\) : list;\s*if \(left\.length !== list\.length\) putOps\(left\);/);
    const at = (f, a) => {
      const body = new RegExp(`const ${f} = [\\s\\S]*?\\n  \\};`).exec(s)?.[0] ?? "";
      assert.ok(body, f);
      return (x) => body.indexOf(x);
    };
    // Add note: drawn, the place let go of, then sent; named, every change follows; refused, all of it goes.
    const add = at("addNote");
    assert.ok(add("drawOp({") > 0 && add("drawOp({") < add("run({ ok: true, command: DELIVERABLE_COMMANDS.noteAdd"), "drawn before note_add");
    assert.ok(add("setSelection(null)") < add("run({ ok: true"), "the place let go of at once");
    for (const x of ["putOps(renameNoteOps(opsNow, temp, real));", "if (untrack(selectedNote) === temp) setSelectedNote(real);", "setGone((g) => new Set([...g, real]))", "settleOp(key);", "putOps(opsNow.filter((o) => o.key !== key && (o.kind === \"add\" || o.note !== temp)));"]) assert.ok(add(x) > 0, x);
    // In flight: a follow-up command waits for the hub's name (as pageNotes.ts::notesLanded waits for its notes).
    // Never an `opt:dnt:` id to the hub: one taken unnamed (or never added here) rejects in plain words.
    assert.match(s, /const landedId = \(id: string\): Promise<string \| null> => \{\s*const real = named\.get\(id\);\s*if \(real\) return Promise\.resolve\(real\);\s*if \(!isOptimisticNote\(id\)\) return Promise\.resolve\(id\);\s*return adding\.get\(id\) \?\? Promise\.reject\(new Error\(NOTE_UNNAMED\)\);\s*\};/);
    has(surf, "() => named.get(temp) ?? Promise.reject(new Error(NOTE_UNNAMED)),");
    assert.doesNotMatch(s, /adding\.delete\(/, "kept once landed: a later change still reads how its add ended");
    const edit = at("editDraft");
    assert.ok(edit("drawOp(") < edit("landedId(n.id)") && edit("landedId(n.id)") < edit("run({ ...plan, args: { ...plan.args, note: id } }, send)"));
    assert.ok(edit("dropOp(key);") > 0 && edit("settleOp(key)") > 0);
    // Its add refused: the edit's own patch dropped, never left drawn; taken unnamed: dropped and said.
    assert.ok(edit("if (!id) return void dropOp(key);") > 0);
    assert.equal(at("editDraft")('refusedAway("Edit not saved", e);') > 0, true);
    assert.equal(code(read(surf)).match(/const editDraft = [\s\S]*?\n  \};/)[0].split('refusedAway("Edit not saved", e);').length, 3, "said for a refusal and for a draft not named yet");
    assert.ok(at("discard")("if (!id) return void unhide([n.id]);") > 0, "a refused add's discard leaves nothing hidden");
    const discard = at("discard");
    assert.ok(discard("hide([n.id]);") > 0 && discard("hide([n.id]);") < discard("landedId(n.id)"), "gone before note_discard");
    // Said once the hub took it, never over a draft a refusal brought back.
    assert.ok(discard("run({ ...plan, args: { ...plan.args, note: id } }, send).then(") < discard('props.onSaid?.("Note discarded");'), "said after note_discard");
    assert.equal(s.split('props.onSaid?.("Note discarded");').length, 2, "said in the one place");
    assert.ok(discard('props.onSaid?.("Note discarded");') < discard("unhide([n.id, id]);"), "refused: back, nothing said of a discard");
    const status = at("setStatus");
    assert.ok(status("drawOp({ kind: \"patch\", note: n.id, fields: statusPatch(status, props.me, Date.now()) })") < status("landedId(n.id)"));
    assert.ok(status("dropOp(key);") > 0 && status("dropOp(key);") < status("throw e;"), "refused: back, and Notes told why");
    // Notes closed before the answer: the file's banner says it, and what did not happen.
    has(surf, "if (!untrack(notesShown)) refuse(new Error(`${what}. ${e instanceof Error ? e.message : String(e)}`));");
    for (const [f, what] of [["addNote", '"Note not added"'], ["editDraft", '"Edit not saved"'], ["discard", '"Note not discarded"'], ["setStatus", 'status === "resolved" ? "Note not resolved" : "Note not reopened"']]) assert.ok(at(f)(`refusedAway(${what}, e);`) > 0, f);
  });

  test("Send: drawn as sent at once, then what is in flight lands, then ONE batch; refused, every part taken back", () => {
    const s = code(read(surf));
    const body = /const sendAllNow = async[\s\S]*?\n  \};/.exec(s)?.[0] ?? "";
    const at = (x) => body.indexOf(x);
    assert.ok(at("flushEdits()") < at("drawOp({ kind: \"patch\", note: d.id, fields: { batch_state: \"sent\", sent_at: at } })"), "after the save");
    const landed = "await Promise.allSettled(waiting.map((d) => landedId(d.id)))";
    assert.ok(at("setSentEditsTo(edits.toRevision)") < at(landed), "edits marked sent at once");
    assert.ok(at(landed) < at("await Promise.allSettled([...writing])"));
    // A draft taken unnamed stays in Ready to send: its sent patch dropped; with nothing else, said, never silent.
    assert.ok(at("for (const k of stay) dropOp(k);") > at(landed));
    assert.ok(at("if (unnamed.size) refuse(new Error(`Not every draft was sent. ${NOTE_UNNAMED}`));") > at("await send(batch.command"));
    assert.ok(at("await Promise.allSettled([...writing])") < at("await send(batch.command"), "edits and discards land before the batch");
    assert.match(body, /const rollback = \(\) => \{\s*for \(const k of keys\) dropOp\(k\);\s*letGo\(\);\s*if \(edits\) setSentEditsTo\(editsWere\);\s*\};/);
    // Whatever throws once the replies are taken (the plan, the drawing, a wait, the hub): they wait again and all that
    // was drawn is taken back, in one `finally` over all of it.
    assert.match(body, /taken = true;\s*\} else if \(stay\.size\) \{\s*throw new Error\(NOTE_UNNAMED\);\s*\}\s*\}\s*\} finally \{\s*queued\.done\(taken\);\s*if \(!taken\) rollback\(\);\s*\}/);
    const tries = at("try {");
    assert.ok(at("takeBatchReplies(") < tries && tries < at("const sendable = planSendUpdates("), "nothing that can throw is outside it");
    assert.match(body, /if \(taken && batch\?\.ok\) \{\s*letGo\(\);\s*for \(const k of keys\) settleOp\(k\);/);
    // One send at a time, as before (`#14990` P2-N7).
    assert.match(s, /const run = sending\.then\(\(\) => sendAllNow\(text, about, pressed\)\);\s*sending = run\.catch\(\(\) => undefined\);/);
    // The replies on their way leave Waiting to send; one written again since waits again.
    assert.match(s, /for \(const \[note, body\] of going\) if \(left\.get\(note\) === body\) left\.delete\(note\);/);
    // A picture's replies stay with the Markdown deliverable they are in (`replyKey`, #38104).
    assert.match(s, /const queued: ReservedReplies = replyKey\(\) === props\.deliverable\.id \? takeBatchReplies\(replyKey\(\)\) : \{ deliverable: replyKey\(\), replies: \[\]/);
  });

  test("Notes: the field is empty at once and never locked; refused, the words come back only into an empty field", () => {
    const o = code(read(overlay));
    assert.doesNotMatch(o, /busy\(\)|setBusy/, "nothing locks a field while the hub answers");
    const add = /const add = \(\) => \{[\s\S]*?\n  \};/.exec(o)?.[0] ?? "";
    const at = (x) => add.indexOf(x);
    assert.ok(at("props.onAdd(sending, spoken, carried, shownOf(held))") < at('setBody("");') && at('setBody("");') < at("void going.catch("), "cleared at once, before any answer");
    assert.ok(at("if (carried) dropSent(slot, carried);") > 0 && at("setAddSpoken(false);") > 0);
    assert.ok(at('setError({ what: "Note not added", why: words(e) });') > 0 && at('setError({ what: "Note not added", why: words(e) });') < at("if (holds(body(), slot)) return;") && at("if (holds(body(), slot)) return;") < at("setBody(sending);"), "never written over");
    has(overlay, "const going = props.onEdit(n, saving, spoken, carried, shownOf(held)); closeEdit(n);", "the edit closes at once");
    // Refused, the edit opens again on what was written, only where no edit is open; another's open, it waits for its own.
    has(overlay, "const back: Edit = { body: saving, spoken, held: again(held) }; if (editing() === null) showEdit(id, back); else if (editing() !== id) unsaved.set(id, back);");
    has(overlay, "const kept = unsaved.get(n.id); unsaved.delete(n.id);");
    has(overlay, '<button type="button" class="dlv-link" onClick={() => discardDraft(n)}>');
    // An edit opened on a draft the hub names meanwhile stays open on it.
    has(overlay, "const now = was ? renamed?.get(was) : undefined;");
    has(surf, "renamed={renamed()}");
    has(overlay, "{(e) => <Refused what={e().what} why={e().why}", "what did not happen, and why");
  });

  test("the tray folds at once; its Send is never stuck on Sending over something new", () => {
    const t = code(read(tray));
    assert.match(t, /createEffect\(\s*\(\) => props\.summary,\s*\(\) => void setSending\(false\),\s*\{ defer: true \},\s*\);/);
    has(tray, "const why = () => props.error || error();");
    has(tray, 'what={props.sendWord === "Start thread" ? "Thread not started" : "Updates not sent"}');
    // The host's refusal goes with what it was about: nothing waits any more, nothing was refused.
    has(surf, "createEffect( () => !!summary(), (waits) => void (!waits && setTrayRefusal(\"\")), { defer: true }, );");
    has(surf, 'onDismissError={() => setTrayRefusal("")}');
  });

  test("one refusal callout for Notes and the tray: an alert, its mark, Dismiss; a flat tint, no line, a finger's 44", () => {
    const r = "deliverables/notes/Refused.tsx";
    has(r, '<p class="dlv-refused-t" role="alert">');
    has(r, '<button type="button" class="dlv-refused-x" aria-label="Dismiss" title="Dismiss"');
    const css = `\n${read("deliverables/notes/refused.css")}`;
    const base = /\n:is\(\.dlv-notes-list,\.dlv-tray-foot\)>\.dlv-refused\{([^}]*)\}/.exec(css)?.[1] ?? "";
    assert.match(base, /background:color-mix\(in srgb,var\(--u-fault\) 13%,var\(--u-ground\)\)/);
    assert.match(base, /border-radius:var\(--u-r-panel\)/);
    assert.doesNotMatch(base, /border:|box-shadow|outline/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*:is\(\.dlv-notes-list,\.dlv-tray-foot\)>\.dlv-refused\{[^}]*\}\s*\.dlv-refused>\.dlv-refused-x\{width:44px;height:44px;/);
  });
});

describe("UX-37(3): a Home row's preview drops a table's pipes and separator rows", () => {
  test("cleanWords", async () => {
    const E = await load("attach/entityMeta");
    const cases = [
      ["| step | result |\n|---|---|\n| build | exit 0 |", "step result build exit 0"],
      ["|---|---|", ""],
      ["| :---: | ---: |", ""],
      ["| :--- | :---: | ---: |", ""],
      ["| Col A | Col B |", "Col A Col B"],
      ["|---|---|---", ""],
      ["| Col A | Col B |\n|---|---|---", "Col A Col B"],
      ["Totals by region:\n| Region | Spent |\n|---|---", "Totals by region: Region Spent"],
      ["---|---", ""],
      [":---|---:|", ""],
      ["| Region | Spent | |---|---| | Gulf | 31,200 |", "Region Spent Gulf 31,200"],
      // Words with dashes are never cells.
      ["foo - bar", "foo - bar"],
      ["run it with --flag", "run it with --flag"],
      ["run --flag | grep x", "run --flag grep x"],
      ["A well-known co-op - not a list", "A well-known co-op - not a list"],
      ["a -- b", "a -- b"],
      // A table with no outer pipes: its separator row up to its line's end, aligned or not.
      ["a | b\n--- | ---\n1 | 2", "a b 1 2"],
      ["a | b\n:--- | ---:\n1 | 2", "a b 1 2"],
      ["a | b\n:---: | :---:\n1 | 2", "a b 1 2"],
      ["a|b\n---|---\n1|2", "a b 1 2"],
      ["Region | Spent\n:--- | ---:", "Region Spent"],
      ["x --- | y", "x --- y"],
    ];
    for (const [raw, want] of cases) assert.equal(E.cleanWords(raw), want, JSON.stringify(raw));
  });

  test("cleanWords stays linear over long runs of space, newlines, pipes and dashes", async () => {
    const E = await load("attach/entityMeta");
    const n = 60_000;
    for (const raw of [`a${" ".repeat(n)}b`, `a${"\t".repeat(n)}b`, `a${"\n".repeat(n)}b`, `a |${"\n".repeat(n)}x`, " -".repeat(n / 2) + "x", "| ".repeat(n / 2) + "x", `${"-".repeat(n)} x`]) {
      const t = performance.now();
      E.cleanWords(raw);
      const ms = performance.now() - t;
      assert.ok(ms < 250, `${JSON.stringify(raw.slice(0, 8))}…: ${Math.round(ms)}ms`);
    }
    assert.equal(E.cleanWords(`a${" ".repeat(n)}b`), "a b");
  });

  test("App: the row's line is the cleaned words, and none is drawn when none are left", () => {
    const app = code(read("App.tsx"));
    assert.match(app, /<Show when=\{cleanWords\(str\(row\(\)\.last_line\)\)\}>\s*\{\(line\) => <span class="ht-line one" dir=\{nameDir\(line\(\)\)\}>\{line\(\)\}<\/span>\}\s*<\/Show>/);
    assert.doesNotMatch(app, /<span class="ht-line one"[^>]*>\{str\(row\(\)\.last_line\)\}<\/span>/);
    assert.match(app, /import \{ cleanWords \} from "\.\/attach\/entityMeta";/);
  });
});
