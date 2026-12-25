// Deliverable V2 visibility and Google Docs–style threaded notes (waves/active #36396): the pure parts run here with no
// page, and the wiring that needs one is read from its source.
//   A2  `deliverable_commit` anchors its card to the turn that committed V2 (`deliverablePlacement.ts`).
//   A1  every surface showing a file reads it again when it changes (`deliverableBus.ts`), a card's crop and the Side
//       Panel on `refreshKey`, a card's crop showing the proposal its head names.
//   A3  Asks, Notices, Files and the overlay offer `Rev N ▾`; an ask's pin and a notice offer `View Rev N` by Compare.
//   A4  the newest proposal and the head one tap away (main's Iter 1.6 pill and head button, fed by onPickRevision).
//   B1  replies ride in the batch (`replies`, reply-only too, `reopen`), and an older hub takes each on its own.
//   B3  a card's status token, its thread, its queued reply inside it, its foot; Escape never closes on an IME.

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
const settle = async () => {
  for (let i = 0; i < 24; i++) await Promise.resolve();
};

const rev = (id, seq, state = "committed", extra = {}) => ({ id, seq, state, parents: [], actor: { kind: "thread", thread: "thr_a" }, created_at: 1, ...extra });

describe("A2: a V2 committed with deliverable_commit anchors its card", () => {
  test("the commit tool, by id and by label, is a call that writes the file", async () => {
    const P = await load("thread/deliverablePlacement");
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverable_commit" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "mcp__pill__deliverable_commit" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "mcp:pill:deliverable_commit" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Commit a deliverable revision" }), true);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Committed the deliverable" }), true);
    // Reads stay reads.
    assert.equal(P.writesDeliverable({ kind: "action", toolId: "deliverables_notes" }), false);
    assert.equal(P.writesDeliverable({ kind: "action", text: "Read the deliverable" }), false);
  });
});

describe("A1: the deliverable bus", () => {
  test("one read per surface per task, however often the change is said; a listener let go hears nothing", async () => {
    const B = await load("deliverables/deliverableBus");
    let a = 0;
    let b = 0;
    const stopA = B.onDeliverableChanged("dlv_1", () => a++);
    const stopB = B.onDeliverableChanged("dlv_2", () => b++);
    B.notifyDeliverableChanged("dlv_1");
    B.notifyDeliverableChanged("dlv_1");
    B.notifyDeliverableChanged("dlv_1");
    assert.equal(a, 0, "told a microtask later, never in the same turn");
    await settle();
    assert.equal(a, 1, "said three times in one task: one read");
    assert.equal(b, 0, "another file's surfaces hear nothing");
    stopA();
    B.notifyDeliverableChanged("dlv_1");
    await settle();
    assert.equal(a, 1);
    assert.equal(B.listenerCount("dlv_1"), 0);
    B.notifyDeliverableChanged(null);
    B.notifyDeliverableChanged("");
    stopB();
  });

  test("a listener that throws never keeps the others from reading", async () => {
    const B = await load("deliverables/deliverableBus");
    let ok = 0;
    const s1 = B.onDeliverableChanged("dlv_t", () => {
      throw new Error("boom");
    });
    const s2 = B.onDeliverableChanged("dlv_t", () => ok++);
    B.notifyDeliverableChanged("dlv_t");
    await settle();
    assert.equal(ok, 1);
    s1();
    s2();
  });

  test("a change one surface found is said once for all (#36396 m-A): N surfaces, N reads, never N²; the finder skipped", async () => {
    const B = await load("deliverables/deliverableBus");
    // Three surfaces showing one file, each reading again when told and saying what its read found, as DeliverableView.
    const reads = [0, 0, 0];
    const seen = ["r1|", "r1|", "r1|"];
    let hub = "r1|";
    const surfaces = [0, 1, 2].map((i) => {
      const heard = () => {
        reads[i]++;
        const was = seen[i];
        seen[i] = hub;
        B.deliverableSeen("dlv_n", hub, was !== hub, heard);
      };
      return { heard, stop: B.onDeliverableChanged("dlv_n", heard) };
    });
    // Their first reads: nothing said, the key set.
    for (const s of surfaces) B.deliverableSeen("dlv_n", "r1|", false, s.heard);
    await settle();
    assert.deepEqual(reads, [0, 0, 0], "a first read says nothing");
    // The agent's V2 lands; surface 0's timer finds it.
    hub = "r2|";
    seen[0] = hub;
    B.deliverableSeen("dlv_n", hub, true, surfaces[0].heard);
    await settle();
    await settle();
    assert.deepEqual(reads, [0, 1, 1], "the others read once each; the finder never again; none of them says it again");
    // Said again by a surface that already read it: nothing.
    B.deliverableSeen("dlv_n", "r2|", true, surfaces[1].heard);
    await settle();
    assert.deepEqual(reads, [0, 1, 1]);
    // A proposal declined and another proposed between two reads: the key moves, so it is said.
    hub = "r2|r4";
    seen[2] = hub;
    B.deliverableSeen("dlv_n", hub, true, surfaces[2].heard);
    await settle();
    await settle();
    assert.deepEqual(reads, [1, 2, 1]);
    for (const s of surfaces) s.stop();
    assert.equal(B.listenerCount("dlv_n"), 0);
  });

  test("a change said for every surface (a command) reads each once, and the first read after it says nothing more", async () => {
    const B = await load("deliverables/deliverableBus");
    let a = 0;
    let b = 0;
    let hub = "r1|";
    const ha = () => {
      a++;
      B.deliverableSeen("dlv_c", hub, true, ha);
    };
    const hb = () => {
      b++;
      B.deliverableSeen("dlv_c", hub, true, hb);
    };
    const sa = B.onDeliverableChanged("dlv_c", ha);
    const sb = B.onDeliverableChanged("dlv_c", hb);
    B.deliverableSeen("dlv_c", hub, false, ha);
    hub = "r2|";
    B.notifyDeliverableChanged("dlv_c");
    await settle();
    await settle();
    assert.deepEqual([a, b], [1, 1], "one read each: the reads it asked for are not news");
    // Two surfaces saying two different keys in one task: every surface reads (the finder of the first is stale now).
    hub = "r4|";
    B.deliverableSeen("dlv_c", "r3|", true, ha);
    B.deliverableSeen("dlv_c", "r4|", true, hb);
    await settle();
    await settle();
    assert.deepEqual([a, b], [2, 2]);
    sa();
    sb();
    // No surface left: nothing kept, and a read of a file nobody shows says nothing.
    B.deliverableSeen("dlv_c", "r9|", true);
    assert.equal(B.listenerCount("dlv_c"), 0);
  });

  test("a command names its file by `deliverable`; a note's own command names none", async () => {
    const B = await load("deliverables/deliverableBus");
    assert.equal(B.commandDeliverable({ deliverable: "dlv_9", notes: [] }), "dlv_9");
    assert.equal(B.commandDeliverable({ note: "dnt_1", reply: "ok" }), null);
    assert.equal(B.commandDeliverable(null), null);
  });

  test("the hub bridge says every command's file changed, and every host listens", () => {
    const bridge = code(read("deliverables/hubBridge.ts"));
    assert.match(bridge, /notifyDeliverableChanged\(commandDeliverable\(args\)\);/);
    assert.match(bridge, /export \{ deliverableSeen, notifyDeliverableChanged, onDeliverableChanged \} from "\.\/deliverableBus";/);
    const view = code(read("deliverables/DeliverableView.tsx"));
    assert.match(view, /refreshKey\?: string \| number \| null;/);
    assert.match(view, /const refreshWanted = createMemo\(/, "keyed on a memo (solid-2-ui-hazards §1)");
    assert.match(view, /createEffect\(refreshWanted, \(\) => void readAll\(\), \{ defer: true \}\);/);
    assert.match(view, /const busId = createMemo\(/);
    assert.match(view, /return onDeliverableChanged\(id, heard\);/, "one listener for the surface's life, known to the bus");
    assert.match(view, /if \(r\) notifyDeliverableChanged\(r\.id\);/, "a note's own commands tell the other surfaces too");
    // A read that finds a newer head or proposal tells the others (a card never reads on a timer); never for its first
    // read; once for every surface, never again by each (m-A); the proposals by id.
    assert.match(view, /deliverableSeen\(detail\.deliverable\.id, seenNow, revisionsSeen !== null && revisionsSeen !== seenNow, heard\);/);
    assert.match(view, /const proposals = mergeRevisions\(detail, revs\.revisions \?\? \[\]\)\.filter\(\(r\) => r\.state === "proposed"\)\.map\(\(r\) => r\.id\);/);
    assert.doesNotMatch(view, /notifyDeliverableChanged\(detail\.deliverable\.id\)/);
    assert.match(view, /const reset = \(\) => \{\s*reads\.reset\(\);\s*revisionsSeen = null;/);
    const shared = code(read("deliverables/sharedSurface.tsx"));
    assert.match(shared, /refreshKey=\{p\(\)\.refreshKey\}/);
    const thread = code(read("thread/Thread.tsx"));
    assert.match(thread, /refreshKey=\{besideRefresh\(\)\}/, "the Side Panel reads again as the thread's list moves");
  });

  test("a card's crop follows its head: refreshKey, the proposal its head names, and a list read again tells the app", () => {
    const card = code(read("thread/DeliverableCard.tsx"));
    assert.match(card, /refreshKey=\{cropRefresh\(\)\}/);
    // The thread's own pin first, a release's head, else the proposal the head names (`inlineRev`).
    assert.match(card, /rev=\{inlineRev\(props\.deliverable, release\(\), cropRev\(\)\)\}/);
    // The head and the crop name one revision (Review 1 m2): a proposal newer than the head, else the head.
    assert.match(card, /return p && \(!h \|\| p\.seq > h\.seq\) \? p : \(h \?\? p\);/);
    assert.match(card, /const r = shownRev\(\);\s*return r && r\.state === "proposed" \? r\.id : null;/, "the crop shows what the head names");
    assert.match(card, /for \(const moved of movedDeliverables\(untrack\(list\), fresh\)\) notifyDeliverableChanged\(moved\);/);
    assert.match(card, /case "proposed":\s*return `Proposed rev \$\{r\.seq\}`;/);
    assert.match(card, /createEffect\(cardId, \(id\) => onDeliverableChanged\(id, \(\) => setChanged\(\(n\) => n \+ 1\)\)\);/);
  });
});

describe("A3/A4: every host switches revisions, and the newest is one tap away", () => {
  test("Asks, Notices, Files and the overlay pass onPickRevision and let go of a pick when the pin moves", () => {
    const ask = code(read("asks/AskPin.tsx"));
    assert.match(ask, /onPickRevision=\{props\.onPickRevision\}/);
    assert.match(ask, /createEffect\(pinnedRevs, \(_, was\) => \{\s*if \(was !== undefined\) setPicked\(new Map\(\)\);/);
    assert.match(ask, /const askKey = createMemo\(\(\) => props\.ask\);\s*createEffect\(\s*askKey,/, "keyed on a memo (Review 1 m5)");
    assert.match(ask, /onDeliverableChanged\(id, \(\) => setAgain\(\(n\) => n \+ 1\)\)/);
    const notice = code(read("asks/NoticeView.tsx"));
    assert.match(notice, /onPickRevision=\{pickRevision\}/);
    assert.match(notice, /createEffect\(pinnedKey, \(_, was\) => \{\s*if \(was !== undefined\) setPicked\(null\);/);
    assert.match(notice, /const pins = usePins\(\(\) => props\.notice, true, undefined, \(\) => row\(\)\?\.rev\);/, "the Inbox card reads a pin made again");
    const files = code(read("files/Files.tsx"));
    assert.match(files, /onPickRevision=\{match \? \(r, opts\) => setReaderRev\(/);
    const overlay = code(read("deliverables/DeliverableOverlay.tsx"));
    assert.match(overlay, /onPickRevision=\{o\.target\.kind === "deliverable" \?/);
    const view = code(read("asks/AskView.tsx"));
    assert.match(view, /askRev=\{ask\(\)\?\.rev as number \| string \| undefined\}/);
  });

  test("the newest proposal and the head are one tap away on every host that switches revisions (main's Iter 1.6 pill and head button)", () => {
    const surf = code(read("deliverables/DeliverableSurface.tsx"));
    // The proposal pill opens the newest proposal in place through the host's onPickRevision (#30840); the head button
    // (`Edit Rev N` / `Latest, Rev N`) takes an older revision back to the head. Both need the host's onPickRevision,
    // which Asks, Notices, Files and the overlay now pass (#36396 A3/A4).
    assert.match(surf, /if \(p && props\.onPickRevision\) return \(\) => props\.onPickRevision!\(p\);/);
    assert.match(surf, /const offersHead = \(\) => offBehind\(\) && !!props\.onPickRevision/);
    assert.doesNotMatch(surf, /dlv-latest|bannerView/, "no second Latest chip or banner View Rev beside main's");
    // One way to the newer revision on an ask and a notice (Review 1 P2-5): the bar's head button or the proposal pill,
    // never a row of their own beside them.
    for (const f of ["asks/AskPin.tsx", "asks/NoticeView.tsx", "asks/ask-view.css"]) assert.doesNotMatch(read(f), /akp-newer|akp-view-rev|View Rev/, f);
  });
});

describe("B1: replies ride in the batch", () => {
  test("planSendUpdates carries replies, a reply-only batch included; a blank reply never goes", async () => {
    const M = await load("deliverables/notes/notesModel");
    const me = { kind: "member", member: "mem_1" };
    const only = M.planSendUpdates("dlv_1", [], me, "thr_1", null, "", [{ note: "dnt_1", body: "Agreed" }]);
    assert.equal(only.ok, true);
    assert.deepEqual(only.args, { deliverable: "dlv_1", notes: [], thread: "thr_1", replies: [{ note: "dnt_1", body: "Agreed" }] });
    const blank = M.planSendUpdates("dlv_1", [], me, "thr_1", null, "", [{ note: "dnt_1", body: "   " }]);
    assert.equal(blank.ok, false, "nothing to send");
    const draft = { id: "dnt_d", deliverable: "dlv_1", batch_state: "draft", author: me };
    const both = M.planSendUpdates("dlv_1", [draft], me, "thr_1", null, "", [{ note: "dnt_2", body: "Yes", reopen: true, voice: true }]);
    assert.deepEqual(both.args.notes, ["dnt_d"]);
    assert.deepEqual(both.args.replies, [{ note: "dnt_2", body: "Yes", reopen: true, voice: true }]);
  });

  test("a hub that takes replies: one command; one that refuses them: each reply on its own (reopen first), then the rest", async () => {
    const H = await load("deliverables/holdCompat");
    const calls = [];
    const takes = H.repliesState();
    await H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "d", notes: [], replies: [{ note: "n1", body: "a" }] }, async (n, a) => void calls.push([n, a]), takes);
    assert.equal(calls.length, 1);
    assert.equal(takes.takes(), true);

    const old = [];
    const refuses = H.repliesState();
    const send = async (n, a) => {
      if ("replies" in a) throw new Error("unknown field `replies`, expected one of `deliverable`, `notes`");
      old.push([n, a]);
      return { ok: true };
    };
    const written = [];
    const out = await H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "d", notes: [], replies: [{ note: "n1", body: "a", reopen: true }, { note: "n2", body: "b", voice: true }] }, send, refuses, (note, body) => written.push([note, body]));
    assert.deepEqual(written, [["n1", "a"], ["n2", "b"]], "each said as the hub takes it (Review 1 P2-2)");
    assert.deepEqual(old, [
      ["deliverable.note_update", { note: "n1", status: "open" }],
      ["deliverable.note_update", { note: "n1", reply: "a" }],
      ["deliverable.note_update", { note: "n2", reply: "b", voice: true }],
    ], "a reply-only batch is done once its replies are written");
    assert.deepEqual(out, {});
    assert.equal(refuses.takes(), false);

    old.length = 0;
    await H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "d", notes: ["dnt_x"], replies: [{ note: "n3", body: "c" }] }, send, refuses);
    assert.deepEqual(old, [
      ["deliverable.note_update", { note: "n3", reply: "c" }],
      ["deliverable.note_send_batch", { deliverable: "d", notes: ["dnt_x"] }],
    ], "never sent the field again on this line; the drafts still go");

    old.length = 0;
    await H.sendRepliesAware("deliverable.answer_review", { ask: "ask_1", attached_note_ids: [], replies: [{ note: "n4", body: "d" }] }, send, refuses);
    assert.deepEqual(old, [["deliverable.note_update", { note: "n4", reply: "d" }]], "an answer with nothing but replies sends no empty review");
  });

  test("an older hub that takes one reply and refuses the next: the one taken is said written, never posted again", async () => {
    const H = await load("deliverables/holdCompat");
    const state = H.repliesState();
    state.set(false);
    const written = [];
    const send = async (n, a) => {
      if (a.note === "n2") throw new Error("refused");
      return {};
    };
    await assert.rejects(H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "d", notes: [], replies: [{ note: "n1", body: "a" }, { note: "n2", body: "b" }] }, send, state, (note) => written.push(note)), /refused/);
    assert.deepEqual(written, ["n1"]);
  });

  test("any other refusal is the caller's", async () => {
    const H = await load("deliverables/holdCompat");
    await assert.rejects(
      H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "d", notes: [], replies: [{ note: "n1", body: "a" }] }, async () => {
        throw new Error("note not found");
      }, H.repliesState()),
      /note not found/,
    );
  });

  test("the queue: reopen marks, a batch's replies, and a reply written again while the batch was out stays", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("dlv_q", "n1", "Done", false, true);
    Q.queueReply("dlv_q", "n2", "Why?", true);
    Q.queueReply("dlv_q", "n3", "   ");
    await settle();
    assert.deepEqual([...Q.reopenReplies("dlv_q")], ["n1"]);
    const batch = Q.takeBatchReplies("dlv_q");
    assert.deepEqual(batch.replies, [
      { note: "n1", body: "Done", reopen: true },
      { note: "n2", body: "Why?", voice: true },
    ], "a blank reply stays queued, never sent");
    Q.queueReply("dlv_q", "n2", "Why, exactly?");
    await settle();
    batch.done(true);
    await settle();
    assert.deepEqual([...Q.queuedReplies("dlv_q").entries()], [["n2", "Why, exactly?"], ["n3", "   "]]);
    assert.equal(Q.reopenReplies("dlv_q").size, 0, "a reply sent takes its reopen mark with it");
    Q.queueReply("dlv_q", "n2", null);
    await settle();
    assert.equal(Q.queuedReplies("dlv_q").has("n2"), false, "Remove");
    Q.clearReplies("dlv_q");
  });

  test("a batch takes its replies (Review 1 P2-1): a second send meanwhile carries none of them, whichever ends first", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("dlv_r", "n1", "Agreed");
    Q.queueReply("dlv_r", "n2", "Not yet", false, true);
    await settle();
    const first = Q.takeBatchReplies("dlv_r");
    assert.deepEqual(first.replies.map((r) => r.note), ["n1", "n2"]);
    Q.queueReply("dlv_r", "n3", "One more");
    await settle();
    const second = Q.takeBatchReplies("dlv_r");
    assert.deepEqual(second.replies.map((r) => r.note), ["n3"], "its own alone: the first's are already on their way, never carried twice");
    second.done(true);
    await settle();
    assert.deepEqual([...Q.queuedReplies("dlv_r").keys()], ["n1", "n2"], "the second send's end takes its own reply off the queue, never the first's");
    assert.deepEqual(Q.takeBatchReplies("dlv_r").replies, [], "nor lets them go: still the first's");
    first.done(true);
    await settle();
    assert.equal(Q.queuedReplies("dlv_r").size, 0, "taken: they leave the queue");
  });

  // Fixed cases of what deliverable-revisions.pbt.test.mjs draws in a few percent of its runs only.
  for (const [firstOk, secondOk] of [[true, true], [true, false], [false, true], [false, false]]) {
    test(`two batches out, the later answered first: the later ${secondOk ? "taken" : "refused"}, then the earlier ${firstOk ? "taken" : "refused"}`, async () => {
      const [Q] = await loadMany(["deliverables/replyQueue"]);
      const D = `dlv_o_${firstOk}_${secondOk}`;
      Q.queueReply(D, "n1", "First");
      await settle();
      const first = Q.takeBatchReplies(D);
      Q.queueReply(D, "n2", "Second");
      await settle();
      const second = Q.takeBatchReplies(D);
      assert.deepEqual([first, second].map((s) => s.replies.map((r) => r.note)), [["n1"], ["n2"]]);

      second.done(secondOk);
      await settle();
      const afterSecond = secondOk ? [] : ["n2"];
      assert.deepEqual([...Q.queuedReplies(D).keys()], ["n1", ...afterSecond], "the earlier's reply still waits on its own answer");
      assert.deepEqual(Q.batchReplies(D).map((r) => r.note), afterSecond, "and is still held by it: only a refused one is free");

      first.done(firstOk);
      await settle();
      const left = [...(firstOk ? [] : ["n1"]), ...afterSecond];
      assert.deepEqual([...Q.queuedReplies(D).keys()], left, "taken: gone; refused: kept");
      assert.deepEqual(Q.batchReplies(D).map((r) => r.note), left, "nothing is out: every reply that waits is free");
      Q.clearReplies(D);
    });
  }

  test("a batch refused: its replies wait for the next send; one an older hub took on its own leaves at once", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("dlv_s", "n1", "First");
    Q.queueReply("dlv_s", "n2", "Second");
    await settle();
    const r = Q.takeBatchReplies("dlv_s");
    Q.replyWritten("n1", "First");
    await settle();
    assert.deepEqual([...Q.queuedReplies("dlv_s").keys()], ["n2"], "written on its own: gone at once (Review 1 P2-2)");
    r.done(false);
    await settle();
    assert.deepEqual([...Q.queuedReplies("dlv_s").keys()], ["n2"], "the rest wait");
    assert.deepEqual(Q.takeBatchReplies("dlv_s").replies.map((x) => x.note), ["n2"], "free for the next send");
    Q.clearReplies("dlv_s");
  });

  test("an older hub's path: a reopen opens the note first, then writes the reply, and the reply leaves the queue", async () => {
    const [Q, H] = await loadMany(["deliverables/replyQueue", "deliverables/holdCompat"]);
    Q.queueReply("dlv_f", "n1", "Back on", false, true);
    await settle();
    const sent = [];
    const older = H.repliesState();
    older.set(false);
    const batch = Q.takeBatchReplies("dlv_f");
    await H.sendRepliesAware("deliverable.note_send_batch", { deliverable: "dlv_f", notes: [], replies: batch.replies }, async (name, args) => void sent.push([name, args]), older);
    assert.deepEqual(sent, [
      ["deliverable.note_update", { note: "n1", status: "open" }],
      ["deliverable.note_update", { note: "n1", reply: "Back on" }],
    ]);
    await settle();
    assert.equal(Q.queuedReplies("dlv_f").size, 0, "written on its own: gone before the send ends");
    batch.done(true);
  });

  test("only a send's first done counts (#36396 m-B): a `finally` after done(true) never undoes it", async () => {
    const [Q] = await loadMany(["deliverables/replyQueue"]);
    Q.queueReply("dlv_d", "n1", "Yes");
    await settle();
    const r = Q.takeBatchReplies("dlv_d");
    r.done(true);
    r.done(false);
    await settle();
    assert.equal(Q.queuedReplies("dlv_d").size, 0, "sent stays sent");
    Q.queueReply("dlv_d", "n1", "Again");
    await settle();
    const t = Q.takeBatchReplies("dlv_d");
    t.done(false);
    t.done(true);
    await settle();
    assert.deepEqual([...Q.queuedReplies("dlv_d").values()], ["Again"], "refused stays queued");
    assert.deepEqual(Q.takeBatchReplies("dlv_d").replies.map((x) => x.body), ["Again"], "and free for the next send");
    Q.clearReplies("dlv_d");
  });

  test("every sender lets its replies go in a `finally` (#36396 m-B), and the dead helpers are gone (m-D)", () => {
    const surf = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(surf, /\} finally \{[^{}]*queued\.done\(taken\);\s*if \(!taken\) rollback\(\);\s*\}/);
    assert.doesNotMatch(surf, /queued\.done\((true|false)\)/);
    const ask = code(read("asks/AskPin.tsx"));
    assert.match(ask, /\} finally \{\s*for \(const r of replies\) r\.done\(answered\);\s*\}/);
    assert.doesNotMatch(ask, /release\((true|false)\)/);
    const carry = code(read("deliverables/carry.ts"));
    assert.match(carry, /\} finally \{\s*replies\?\.done\(sent\);\s*\}/);
    assert.doesNotMatch(read("deliverables/replyQueue.ts"), /flushReplies|batchRepliesSent/, "one way off the queue: a send's own `done`");
    assert.doesNotMatch(read("deliverables/surfaceModel.ts"), /newestPast/);
    // The fallback's doc sits on the fallback, never on the hook above it.
    assert.match(read("deliverables/holdCompat.ts"), /replies, is sent as it is\.\n \*\/\nexport async function sendRepliesAware\(/);
  });

  test("notes are read with their replies, and an older hub is read again without", () => {
    const bridge = code(read("deliverables/hubBridge.ts"));
    assert.match(bridge, /include_replies\?: boolean;/);
    assert.match(bridge, /export const NOTES_WITH_REPLIES_MOST = 50;/);
    assert.match(bridge, /return readNotesThreadAware\(\{ deliverable, \.\.\.args \}, /);
    const view = code(read("deliverables/DeliverableView.tsx"));
    assert.match(view, /listAllNotes\(t\.id, threads \? \{ limit: NOTES_WITH_REPLIES_MOST, include_replies: true \} : \{ limit: 100 \}\)/);
  });
});

describe("P1-1: whole threads are told by the page, never by a refusal an older hub never makes", () => {
  test("an older hub ignores include_replies: the short reads stay on; one that says it back turns them off", async () => {
    const H = await load("deliverables/holdCompat");
    const older = H.threadingState();
    const ignores = async () => ({ notes: [{ id: "n1", reply_count: 2 }], more: false });
    await H.readNotesThreadAware({ deliverable: "d", include_replies: true, limit: 50 }, ignores, older);
    assert.equal(older.takes(), false, "no word back: an older hub");
    const asked = [];
    await H.readNotesThreadAware({ deliverable: "d", include_replies: true, limit: 50 }, async (a) => (asked.push(a), { notes: [] }), older);
    assert.deepEqual(asked, [{ deliverable: "d", limit: 50 }], "never asked again on this line");
    const newer = H.threadingState();
    await H.readNotesThreadAware({ deliverable: "d", include_replies: true }, async () => ({ include_replies: true, notes: [{ id: "n1", reply_count: 1, replies: [{ body: "x" }] }] }), newer);
    assert.equal(newer.takes(), true);
    assert.equal(H.pageThreaded({ include_replies: true, notes: [{ reply_count: 3 }] }), false, "said, but a note's replies left out: not whole");
    const plain = H.threadingState();
    await H.readNotesThreadAware({ deliverable: "d" }, async () => ({ notes: [] }), plain);
    assert.equal(plain.takes(), null, "a plain read says nothing either way");
    const view = code(read("deliverables/DeliverableView.tsx"));
    assert.match(view, /const short = !card && hubThreadsNotes\(\) !== true;/, "short reads until whole threads are proven");
  });
});

describe("B3: Google Docs–style thread cards", () => {
  test("status tokens: Agent replied, Resolved by you / Agent with its time, nothing for a plain open thread", async () => {
    const M = await load("deliverables/notes/notesModel");
    const me = { kind: "member", member: "mem_1" };
    const agent = { kind: "thread", thread: "thr_1" };
    const name = (a) => (a.kind === "thread" ? "Agent" : "You");
    assert.deepEqual(M.noteThreadStatus({ status: "open", replies: [{ author: me, body: "?", at: 1 }, { author: agent, body: "Fixed", at: 2 }] }, name), { kind: "agent-replied", words: "Agent replied", at: 2 });
    assert.deepEqual(M.noteThreadStatus({ status: "open", replies: [{ author: agent, body: "x", at: 1 }, { author: me, body: "Thanks", at: 3 }] }, name), { kind: "open", words: "", at: null });
    assert.deepEqual(M.noteThreadStatus({ status: "resolved", resolved_by: me, resolved_at: 9 }, name), { kind: "resolved", words: "Resolved by you", at: 9 });
    assert.deepEqual(M.noteThreadStatus({ status: "resolved", resolved_by: agent, resolved_at: 9 }, name), { kind: "resolved", words: "Resolved by Agent", at: 9 });
    assert.deepEqual(M.noteThreadStatus({ status: "resolved" }, name), { kind: "resolved", words: "Resolved", at: null }, "an older hub's note: no who");
    for (const w of ["Agent replied", "Resolved by you", M.queuedReplyWords(true), M.queuedReplyWords(false)]) assert.doesNotMatch(w, /\.$/, `${w}: a token, never a sentence`);
  });

  test("the foot: Reply + Resolve open; Reply & reopen + Reopen resolved", async () => {
    const M = await load("deliverables/notes/notesModel");
    assert.deepEqual(M.threadActions("open"), { reply: "Reply", toggle: "Resolve", reopens: false });
    assert.deepEqual(M.threadActions("resolved"), { reply: "Reply & reopen", toggle: "Reopen", reopens: true });
    assert.equal(M.queuedReplyWords(false), "You, not sent");
    assert.equal(M.queuedReplyWords(true), "You, reopening, not sent");
  });

  test("the card: tokens in the head, the thread, the queued reply inside with Edit and Remove, Escape guarded for IME", () => {
    const o = code(read("deliverables/notes/NotesOverlay.tsx"));
    assert.match(o, /<span class="dlv-tok dlv-note-rev">\{`Rev \$\{seq\(\)\}`\}<\/span>/);
    assert.match(o, /class=\{\["dlv-tok", "dlv-note-status", `is-\$\{noteThreadStatus\(n, props\.authorName\)\.kind\}`\]\}/);
    assert.match(o, /<ol class="dlv-replies dlv-thread" aria-label="Replies">/);
    assert.match(o, /<div class="dlv-replies dlv-thread is-queued" data-reply="waiting">/);
    assert.match(o, /Remove\s*<\/button>/);
    assert.match(o, /if \(e\.key !== "Escape" \|\| composing\(e\)\) return;/);
    // Closed with what it carries let go (#38963); sent only when it may go (words or attachments, nothing still going up); Escape the mic's while it records.
    assert.match(o, /onKeyDown=\{\(e\) => escapeCloses\(e, \(\) => closeReply\(n\.id\), \(\) => canSend\(replyBody\(\), replyAtt, replyVoice\) && queueReply\(n\), replyVoice\)\}/);
    // Cmd/Ctrl+Enter sends the reply, never mid-composition; the field says what it is for, and its Reply is the primary.
    assert.match(o, /if \(e\.key !== "Enter" \|\| !\(e\.metaKey \|\| e\.ctrlKey\) \|\| composing\(e\)\) return false;/);
    assert.match(o, /if \(submit && submitKeys\(e, \(\) => closeBack\(e\.currentTarget as HTMLElement, submit\)\)\) return;/);
    assert.match(o, /placeholder=\{replyReopens\(\) && n\.status === "resolved" \? "Reply and reopen…" : "Write a reply…"\}/);
    assert.match(o, /<button type="submit" class="dlv-btn is-primary" disabled=\{!canSend\(replyBody\(\), replyAtt, replyVoice\)\} onClick=\{\(e\) => sendBack\(e, \(\) => queueReply\(n\)\)\}>/);
    assert.match(o, /props\.onReply\?\.\(n, replyBody\(\), replySpoken\(\), replyReopens\(\) && n\.status === "resolved", queued\)/);
    assert.doesNotMatch(o, /draggable=\{(true|false)\}/);
    const css = read("deliverables/notes/notes-rail.css");
    assert.match(css, /@media \(pointer:coarse\)\{\.dlv-notes-list \.dlv-note-acts>button[^{]*\{min-height:44px;min-width:44px/);
    const surf = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(surf, /reopenReplies=\{reopenReplies\(replyKey\(\)\)\}/);
  });
});

describe("#36396 post-merge polish (itm_01MADF7YS5HRYNKH53ZGQAMR0E)", () => {
  const ME = { kind: "member", member: "mem_1" };
  const note = (id, at, selector = { kind: "whole" }, extra = {}) => ({ id, selector, author: ME, status: "open", batch_state: "sent", sent_at: at, created_at: at, body: id, ...extra });

  test("m11: cards that share a place read 1a, 1b…; a place alone keeps its bare number; markers keep the number", async () => {
    const M = await load("deliverables/notes/notesModel");
    const cell = { kind: "cell", sheet: "S", cell: "B3" };
    const p = M.partitionNotes([note("a", 1), note("b", 2, cell), note("c", 3), note("d", 4, undefined, { batch_state: "draft", sent_at: undefined })], ME);
    const numbers = M.markerNumbers(p);
    assert.deepEqual(["a", "b", "c", "d"].map((id) => numbers.get(id)), [1, 2, 1, 1], "one marker per place");
    const labels = M.cardLabels(p, numbers);
    assert.deepEqual(["a", "b", "c", "d"].map((id) => labels.get(id)), ["1a", "2", "1b", "1c"]);
    // Past z, a number after a dot: never a symbol.
    const many = M.partitionNotes(Array.from({ length: 28 }, (_, i) => note(`n${i}`, i + 1)), ME);
    const ml = M.cardLabels(many);
    assert.equal(ml.get("n0"), "1a");
    assert.equal(ml.get("n25"), "1z");
    assert.equal(ml.get("n26"), "1.27");
    const surf = code(read("deliverables/DeliverableSurface.tsx"));
    assert.match(surf, /const labels = createMemo\(\(\) => cardLabels\(parts\(\), numbers\(\)\)\);/);
    assert.match(surf, /labels=\{labels\(\)\}/);
    assert.match(code(read("deliverables/notes/NotesOverlay.tsx")), /\{props\.labels\?\.get\(n\.id\) \?\? row\(\)\.number\}/);
  });

  test("m4/m6: every field that sends takes Cmd/Ctrl+Enter and says so; Edit is one primary pill; a draft's edit is the reply's composer", () => {
    const o = code(read("deliverables/notes/NotesOverlay.tsx"));
    assert.match(o, /const SUBMIT_KEYS = "Meta\+Enter Control\+Enter";/);
    assert.equal(o.split("aria-keyshortcuts={SUBMIT_KEYS}").length - 1, 3, "the new note, the reply and the draft's edit");
    // Each guarded as its own button is (`canSend`: words or an attachment, none still going up, the mic not recording).
    assert.match(o, /escapeCloses\(e, \(\) => closeEdit\(n\), \(\) => canSend\(editBody\(\), editAtt, editVoice\) && save\(n\), editVoice\)/);
    // The new note's field sends on the keys but leaves Escape to the frame around Notes.
    assert.match(o, /onKeyDown=\{\(e\) => !addVoice\.on\(\) && submitKeys\(e, \(\) => canSend\(body\(\), addAtt, addVoice\) && add\(\)\)\}/);
    assert.match(o, /<button type="submit" class="dlv-btn is-primary" disabled=\{!canSend\(editBody\(\), editAtt, editVoice\)\} onClick=\{\(e\) => sendBack\(e, \(\) => save\(n\)\)\}>\s*\{sendLabel\("Save", editAtt\)\}\s*<\/button>/);
    assert.match(o, /onSubmit=\{\(e\) => \{\s*e\.preventDefault\(\);\s*save\(n\);\s*\}\}/);
    assert.equal(o.split('<button type="submit" class="dlv-btn is-primary"').length - 1, 3, "Add note, Reply and Save: one primary send each");
    // Three forms side by side, never one in another; Attach and its window stay outside or `type="button"`.
    assert.equal((o.match(/<form\b/g) ?? []).length, 3);
    assert.doesNotMatch(o, /<form\b(?:(?!<\/form>)[\s\S])*<form\b/, "no nested forms");
    // Every Edit (a draft's, a waiting reply's in Ready to send, a queued reply's in its card) is the primary pill.
    // Each `Edit` button's opening tag (its onClick may hold `=>`, so read up to the `>` that ends the tag on its line).
    const edits = [...o.matchAll(/<button\s+type="button"\s+class="([^"]*)"(?:(?!<button)[\s\S])*?>\s*Edit\s*<\/button>/g)].map((m) => m[1]);
    assert.equal(edits.length, 3, `a draft's, a waiting reply's and a queued reply's: found ${edits.length}`);
    for (const c of edits) assert.equal(c, "dlv-link is-primary");
    assert.match(o, /class="dlv-link is-primary" onClick=\{\(e\) => openInto\(e, \(\) => openEdit\(n\), \(\) => editField\)\}/);
    // No focus ring on the reply field (m6): the field's fill and hairline, never a focus-visible border of its own.
    assert.doesNotMatch(read("deliverables/notes/notes-rail.css"), /dlv-input[^{}]*:focus/);
  });

  test("m1/m2/m3/m5: RTL clears both sides, primary pills step past a selected card and deepen on hover and press, the badge and Agent replied share one end", () => {
    const rail = read("deliverables/notes/notes-rail.css");
    assert.match(rail, /\.dlv-notes-list :is\(\.dlv-note-body,\.dlv-note-by,\.dlv-row-actions\)\{margin-inline:0\}/);
    const base = read("deliverables/deliverables.css");
    assert.match(base, /\.dlv-note-body,\.dlv-note-by\{margin-block:4px 0;margin-inline:30px 0;/);
    assert.match(base, /\.dlv-replies\{margin-block:6px 0;margin-inline:30px 0;/);
    assert.match(base, /\.dlv-row-actions\{display:flex;gap:16px;margin-block:6px 0;margin-inline:30px 0\}/);
    assert.match(base, /\.dlv-badge\{margin-inline-start:auto;/);
    assert.doesNotMatch(base, /\.(dlv-note-body|dlv-note-by|dlv-replies|dlv-row-actions|dlv-badge)\{[^}]*margin(-left)?:[^;}]*30px|\.dlv-badge\{margin-left/);
    // Every fill a tint of the ink over the card it sits on (#49152's rule), so it shows on the rail and the sheet alike:
    // a selected card is 8%, so its primary pill rests past it (m2); hovered and pressed each goes deeper (m3).
    const tint = (sel) => Number(rail.match(new RegExp(`${sel.replace(/[.:()]/g, "\\$&")}\\{background-color:color-mix\\(in srgb,var\\(--u-text\\) (\\d+)%,transparent\\)`))?.[1] ?? NaN);
    const pill = ".dlv-link.is-primary";
    const rest = [tint(`.dlv-notes-list ${pill}`), tint(`.dlv-note ${pill}:hover:not(:disabled)`), tint(`.dlv-note ${pill}:active:not(:disabled)`)];
    const sel = [tint(`.dlv-note.is-selected ${pill}`), tint(`.dlv-note.is-selected ${pill}:hover:not(:disabled)`), tint(`.dlv-note.is-selected ${pill}:active:not(:disabled)`)];
    for (const [what, steps] of [["resting", rest], ["selected", sel]]) assert.ok(steps[0] < steps[1] && steps[1] < steps[2], `${what}: rest, hover, press each deeper (${steps})`);
    assert.ok(sel.every((v, i) => v > rest[i]) && sel[0] > 8, `a selected card's pill steps past its 8% (${sel})`);
    // A ghost's hover is a tint too: `--dlv-over` is a fixed tone, darker than a selected card in Dark.
    assert.doesNotMatch(rail, /\.dlv-link:hover:not\(:disabled\)\{background(?:-color)?:var\(/);
    // The agent's tokens likewise: `--dlv-on` is a selected card's own tone, and they were lost on it.
    assert.doesNotMatch(rail.replace(/\/\*[\s\S]*?\*\//g, ""), /var\(--dlv-on\)/);
    // Under a finger: a 32px face in a 44px target (a clear 6px border), the head's 44px taken from the card's own padding.
    assert.match(rail, /\.dlv-notes-list \.dlv-link\{border:6px solid transparent;background-clip:padding-box\}/);
    assert.match(rail, /\.dlv-note-head\{position:relative;min-height:44px;margin-block:-10px;padding-block:10px\}/);
    // What scrolls slips away under the tabs, never cut against them; at rest the fade is the list's own padding. Clear
    // for its first 3px (no speck of a heading's descender), and what is brought into view stops short of it.
    assert.match(rail, /\.dlv-notes-list>\.dlv-notes-scroll\{padding:8px 10px 12px;scroll-padding-block:8px;[^}]*mask-image:linear-gradient\(to bottom,transparent 3px,black 8px\)\}/);
    assert.match(rail, /\.dlv-notes-list \.dlv-note-head>\.dlv-badge\{margin-inline:auto 0\}/);
    assert.match(rail, /\.dlv-notes-list \.dlv-note-head>\.dlv-badge~\.dlv-note-status\.is-agent-replied\{margin-inline-start:0\}/);
  });
});
