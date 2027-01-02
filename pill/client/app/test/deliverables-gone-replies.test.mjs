// A reply waiting on a note that is gone, its draft discarded on another device (`deliverables/goneReplies.ts`, waves/active
// #56237 Minor 1): it leaves the queue only on the hub's own word, so an ask's answer, a notice and Start thread neither
// count it nor have their send refused for it. The pure parts, over a stand-in hub; `AskPin` and `DeliverableView`
// themselves, in Chrome: deliverables-un1-browser.test.mjs.

import { afterEach, describe, test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

const [gone, queue, carry, facts] = await loadMany(["deliverables/goneReplies", "deliverables/replyQueue", "deliverables/carry", "deliverables/readStartFacts"], {
  "../sync": "const status = () => ({ member: 'mem_me' });",
  "./hubBridge": `const listNotes = (id, a) => globalThis.__gone.notes(id, a);
const listAllNotes = async () => ({ notes: [], more: false });
const listRevisions = async () => ({ revisions: [] });
const getDeliverable = async (id) => ({ deliverable: { id, name: "Report.md", archived: false }, head: null, proposed: [] });
const hubHoldsEdits = () => true;
const sendDeliverableCommand = (name, args) => globalThis.__gone.send(name, args);`,
  "./returnedEdits": "const returnedRevision = () => null;",
});

const D = "del_1";
const OPT = "opt:dnt:abc-1";
/** A hub that keeps the notes `ids`, `drafts` of them still drafts: one note read alone, and a batch refused whole for a reply on none, or on a draft. */
const hub = (ids, over = {}, drafts = []) => {
  const h = {
    asked: [],
    sent: [],
    notes: async (_id, a) => (h.asked.push(a), { notes: ids.filter((id) => id === a.note).map((id) => ({ id, batch_state: drafts.includes(id) ? "draft" : "sent" })), more: false }),
    send: async (name, args) => {
      for (const r of args.replies ?? []) {
        if (!ids.includes(r.note)) throw new Error(`No such note ${r.note}`);
        if (drafts.includes(r.note)) throw new Error(`${r.note} is a draft: a draft is sent before it is replied to`);
      }
      h.sent.push([name, args]);
      return {};
    },
    ...over,
  };
  return (globalThis.__gone = h);
};
const waiting = () => [...queue.queuedReplies(D)];
const wait = async (...replies) => {
  for (const [note, body] of replies) queue.queueReply(D, note, body);
  await Promise.resolve();
};
afterEach(async () => {
  queue.clearReplies(D);
  await Promise.resolve();
});

describe("dropGoneReplies", () => {
  test("only the reply whose note the hub says is gone; the others keep their words, marks and place", async () => {
    const h = hub(["dnt_here"]);
    queue.queueReply(D, "dnt_here", "Stays", true, true);
    await wait(["dnt_gone", "Goes"], [OPT, "Not named yet"]);
    await gone.dropGoneReplies(D);
    // Read at once, with nothing awaited in between: what a send takes next.
    assert.deepEqual(waiting(), [["dnt_here", "Stays"], [OPT, "Not named yet"]]);
    const taken = queue.takeBatchReplies(D);
    assert.deepEqual(taken.replies, [{ note: "dnt_here", body: "Stays", voice: true, reopen: true }]);
    taken.done(false);
    assert.deepEqual(h.asked, [{ note: "dnt_here" }, { note: "dnt_gone" }], "each asked for alone, never the stand-in's id");
  });

  test("nothing waiting, only a stand-in's, or every note known to be there: nothing read", async () => {
    const h = hub([]);
    await gone.dropGoneReplies(D);
    await wait([OPT, "Not named yet"], ["dnt_known", "On one just read"]);
    await gone.dropGoneReplies(D, new Set(["dnt_known"]));
    assert.deepEqual(h.asked, []);
    assert.equal(waiting().length, 2);
  });

  test("a read refused, late, or that cannot say: the reply is never lost", async () => {
    await wait(["dnt_x", "Kept"]);
    for (const notes of [
      async () => Promise.reject(new Error("offline")),
      () => new Promise(() => {}),
      async () => null,
      async () => ({}),
      // A hub that predates `note` answers with its list: cut short, or not saying whether it is.
      async () => ({ notes: [{ id: "dnt_1" }], more: true }),
      async () => ({ notes: [{ id: "dnt_1" }] }),
    ]) {
      hub([], { notes });
      const at = Date.now();
      await gone.dropGoneReplies(D, undefined, 30);
      assert.ok(Date.now() - at < 2_000);
      assert.deepEqual(waiting(), [["dnt_x", "Kept"]]);
    }
    assert.equal(gone.GONE_READ_MS, facts.START_READ_MS);
    // The same hub's whole list, without it: gone.
    hub([], { notes: async () => ({ notes: [{ id: "dnt_1" }], more: false }) });
    await gone.dropGoneReplies(D);
    assert.deepEqual(waiting(), []);
  });

  test("says which notes are still drafts, their replies left waiting; one that cannot be read is never called a draft", async () => {
    hub(["dnt_sent", "dnt_draft"], {}, ["dnt_draft"]);
    await wait(["dnt_sent", "Goes"], ["dnt_draft", "Waits"], ["dnt_gone", "Lost"]);
    assert.deepEqual([...(await gone.dropGoneReplies(D))], ["dnt_draft"]);
    assert.deepEqual(waiting(), [["dnt_sent", "Goes"], ["dnt_draft", "Waits"]]);
    hub([], { notes: async () => Promise.reject(new Error("offline")) });
    assert.deepEqual([...(await gone.dropGoneReplies(D))], []);
  });
});

// waves/active #106339 Minor 1: an ask's screen that knew a note was a draft never takes silence for its having been sent.
describe("askGoneReplies", () => {
  const said = async (...a) => {
    const { drafts, unanswered } = await gone.askGoneReplies(D, ...a);
    return [[...drafts], [...unanswered]];
  };

  test("a note the hub named, a draft or not, or said is gone, is answered", async () => {
    hub(["dnt_sent", "dnt_draft"], {}, ["dnt_draft"]);
    assert.deepEqual(await said(), [[], []], "nothing waiting");
    await wait(["dnt_sent", "Goes"], ["dnt_draft", "Waits"], ["dnt_gone", "Lost"], [OPT, "Not named yet"]);
    assert.deepEqual(await said(), [["dnt_draft"], []]);
  });

  test("a read refused, late, or that cannot say is no answer, apart from those that were answered", async () => {
    await wait(["dnt_x", "Kept"], ["dnt_draft", "Waits"]);
    for (const read of [
      async () => Promise.reject(new Error("offline")),
      () => new Promise(() => {}),
      async () => null,
      async () => ({}),
      async () => ({ notes: [{ id: "dnt_1" }], more: true }),
    ]) {
      hub([], { notes: (_id, a) => (a.note === "dnt_x" ? read() : Promise.resolve({ notes: [{ id: a.note, batch_state: "draft" }], more: false })) });
      assert.deepEqual(await said(undefined, 30), [["dnt_draft"], ["dnt_x"]]);
      assert.equal(waiting().length, 2);
    }
  });
});

describe("repliesToSend", () => {
  test("every waiting reply but those on the drafts that go with it, or on one the hub has not named yet", async () => {
    await wait(["dnt_d", "Waits"], [OPT, "Waits too"], ["dnt_1", "Goes"], ["dnt_2", "Goes"]);
    assert.equal(queue.repliesToSend(D, ["dnt_d", "dnt_other"]), 2);
    assert.equal(queue.repliesToSend(D, []), 3, "a draft not known of is counted");
    assert.equal(queue.repliesToSend("del_none", ["dnt_d"]), 0);
  });
});

describe("Start thread", () => {
  // waves/active #59542 Minor 3: the hub names a draft just added while the replies are asked about.
  test("a reply renamed from its stand-in during the check waits: never asked about, never sent with the batch", async () => {
    let answer;
    const h = hub(["dnt_here", "dnt_new"], {}, ["dnt_new"]);
    const notes = h.notes;
    h.notes = async (id, a) => (await new Promise((done) => (answer = done)), notes(id, a));
    await wait([OPT, "Waits"], ["dnt_here", "Round them."]);
    const going = carry.flushDeliverableCarry({ deliverable: D, hasQueuedReplies: true }, "thr_new");
    queue.renameQueuedReply(D, OPT, "dnt_new");
    await Promise.resolve();
    assert.deepEqual(waiting().map(([id]) => id), ["dnt_new", "dnt_here"], "named meanwhile");
    answer();
    assert.deepEqual(await going, { sent: 1, failed: 0 });
    assert.deepEqual(h.asked, [{ note: "dnt_here" }]);
    assert.deepEqual(h.sent.map(([, args]) => args.replies), [[{ note: "dnt_here", body: "Round them." }]]);
    await Promise.resolve();
    assert.deepEqual(waiting(), [["dnt_new", "Waits"]]);
    // Its note sent since, the next send asks about it by its name and takes it.
    const next = hub(["dnt_new"]);
    assert.deepEqual(await carry.flushDeliverableCarry({ deliverable: D, hasQueuedReplies: true }, "thr_new"), { sent: 1, failed: 0 });
    assert.deepEqual([next.asked, next.sent[0][1].replies], [[{ note: "dnt_new" }], [{ note: "dnt_new", body: "Waits" }]]);
  });

  test("the reply on a note gone since is left out, and the rest go in the one batch", async () => {
    const h = hub(["dnt_here"]);
    await wait(["dnt_gone", "Goes"], ["dnt_here", "Round them."]);
    assert.deepEqual(await carry.flushDeliverableCarry({ deliverable: D, draftIds: ["dnt_d"], hasQueuedReplies: true }, "thr_new"), { sent: 2, failed: 0 });
    assert.deepEqual(h.sent, [["deliverable.note_send_batch", { deliverable: D, notes: ["dnt_d"], thread: "thr_new", replies: [{ note: "dnt_here", body: "Round them." }] }]]);
    await Promise.resolve();
    assert.deepEqual(waiting(), []);
  });

  // waves/active #57968 Minor 1: a Send refused turns its note back into a draft, with the reply written meanwhile on it.
  test("the reply on a note still a draft waits, as in the file's own Send; the draft and the rest go", async () => {
    const h = hub(["dnt_d", "dnt_later", "dnt_here"], {}, ["dnt_d", "dnt_later"]);
    // One draft goes in this very batch, the other was made since the brief: the hub's word alone names it.
    await wait(["dnt_d", "Waits"], ["dnt_later", "Waits too"], ["dnt_here", "Round them."]);
    assert.deepEqual(await carry.flushDeliverableCarry({ deliverable: D, draftIds: ["dnt_d"], hasQueuedReplies: true }, "thr_new"), { sent: 2, failed: 0 });
    assert.deepEqual(h.sent, [["deliverable.note_send_batch", { deliverable: D, notes: ["dnt_d"], thread: "thr_new", replies: [{ note: "dnt_here", body: "Round them." }] }]]);
    await Promise.resolve();
    assert.deepEqual(waiting(), [["dnt_d", "Waits"], ["dnt_later", "Waits too"]]);
    // Free for the next send, once their notes have gone.
    const next = queue.takeBatchReplies(D);
    assert.deepEqual(next.replies.map((r) => r.note), ["dnt_d", "dnt_later"]);
    next.done(false);
  });

  test("the hub cannot be asked: a reply on a draft this very batch sends still waits", async () => {
    const h = hub(["dnt_d"], { notes: async () => Promise.reject(new Error("offline")) }, ["dnt_d"]);
    await wait(["dnt_d", "Waits"]);
    assert.deepEqual(await carry.flushDeliverableCarry({ deliverable: D, draftIds: ["dnt_d"], hasQueuedReplies: true }, "thr_new"), { sent: 1, failed: 0 });
    assert.deepEqual(h.sent.map(([, args]) => [args.notes, args.replies]), [[["dnt_d"], undefined]]);
    assert.deepEqual(waiting(), [["dnt_d", "Waits"]]);
  });

  test("nothing but such a reply: nothing sent, and nothing said to have failed", async () => {
    const h = hub([]);
    await wait(["dnt_gone", "Goes"]);
    assert.deepEqual(await carry.flushDeliverableCarry({ deliverable: D, hasQueuedReplies: true }, "thr_new"), { sent: 0, failed: 0 });
    assert.deepEqual([h.sent, waiting()], [[], []]);
  });

  test("pressed before the file is read (`readStartFacts`): gone before the brief counts it", async () => {
    hub(["dnt_here"]);
    await wait(["dnt_gone", "Goes"], ["dnt_here", "Stays"]);
    assert.equal((await facts.readStartFacts(D)).deliverable.id, D);
    assert.deepEqual(waiting(), [["dnt_here", "Stays"]]);
  });

  test("the replies are asked about within the read's own `ms`, and not at all where the caller asks itself", async () => {
    // Only the replies' check hangs: at `ms` the read goes on with the facts it has, never null for it.
    const h = hub([], { notes: (_id, a) => (h.asked.push(a), new Promise(() => {})) });
    await wait(["dnt_x", "Kept"]);
    const at = Date.now();
    assert.equal((await facts.readStartFacts(D, 30))?.deliverable.id, D);
    assert.ok(Date.now() - at < 2_000);
    assert.deepEqual([h.asked, waiting()], [[{ note: "dnt_x" }], [["dnt_x", "Kept"]]]);
    assert.equal((await facts.readStartFacts(D, 30, false)).deliverable.id, D);
    assert.equal(h.asked.length, 1, "asked by its caller alone");
  });
});
