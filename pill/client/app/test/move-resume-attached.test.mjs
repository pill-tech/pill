// Sending the last message again after a move (#44299 P2-1): a block `thread.send_attached` wrote goes again the same
// way, with every comment, reference, view choice, upload and node file it says, so the copy comes back the hub's own
// (`attached: true`), never as plain words (`thread.send`, `attached: false`) drawn with its block as typed text. A
// block that says nothing, or one the member typed in a plain send, goes as words.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load, loadMany } from "./ts.mjs";

const R = await load("thread/moveResume");
const THR = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const ATT = "att_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const ATT2 = "att_01ARZ3NDEKTSV4RRFFQ69G5FAX";
const anchor = { on: "diff", path: "src/pay.ts", line: 4 };
const block = (words, body) => `${words}${words ? "\n\n" : ""}Attached:\n- something\n\n\`\`\`pill-attached\n${JSON.stringify({ v: 1, ...body })}\n\`\`\``;
const last = (rawText, more = {}) => ({ rawText, preview: "", files: [], fileCount: 0, mentions: [], ...more });
const resend = (m) => R.buildResendCommand("thr_1", m, null, () => null);

test("comments, references and view choices go again through send_attached, each in its own field", () => {
  const body = {
    notes: [{ anchor, text: "rename", voice: true }],
    refs: [
      { kind: "task", id: "itm_1", title: "Fix" },
      { kind: "discussion", id: THR, title: "Payments" },
      { kind: "page", id: "pag_1", title: "Spec" },
      { kind: "thread", id: "thr_inline", title: "Inline", inline: true },
    ],
    events: [{ view: "v", event: "pick", data: { n: 1 } }],
  };
  const got = resend(last(block(`Look at [Payments](pill-ref://thread/${THR})`, body)));
  assert.equal(got.name, "thread.send_attached");
  assert.deepEqual(got.args.notes, [{ anchor, text: "rename", voice: true }]);
  assert.deepEqual(got.args.refs, [{ kind: "item", id: "itm_1" }, { kind: "thread", id: THR }, { kind: "page", id: "pag_1" }], "named in place: by its token alone");
  assert.deepEqual(got.args.events, [{ view: "v", event: "pick", data: { n: 1 } }]);
  assert.doesNotMatch(got.args.text, /pill-ref:\/\/|```pill-attached|Attached:/, "the hub's link back as the composer's token, the block left to the hub");
  assert.match(got.args.text, /^Look at \[\[pill:/);
  assert.equal("attachments" in got.args || "files" in got.args, false, "nothing it did not carry");
});

test("a notice goes again as a reference, and as its ID on a hub that takes none", async () => {
  const NTC = "ntc_01ARZ3NDEKTSV4RRFFQ69G5FAZ";
  const listed = "ntc_01ARZ3NDEKTSV4RRFFQ69G5FB0";
  const sent = last(block(`See [Shipped](pill-ref://notice/${NTC})`, { refs: [{ kind: "notice", id: NTC, title: "Shipped", inline: true }, { kind: "notice", id: listed, title: "Old" }, { kind: "ask", id: "ask_1", title: "Ship?" }] }));
  const [N, M] = await loadMany(["attach/noticeRef", "thread/moveResume"]);
  const again = () => M.buildResendCommand("thr_1", sent, null, () => null).args;
  assert.deepEqual([again().text, again().refs], [`See ${NTC}\n${listed}`, [{ kind: "ask", id: "ask_1" }]], "the hub has not said it takes one");
  N.noticeRefOfferedBy(() => true);
  assert.deepEqual([again().text, again().refs], [`See [[pill:ref:notice:${NTC}]]`, [{ kind: "notice", id: listed }, { kind: "ask", id: "ask_1" }]]);
});

test("uploads are named once, a node's files named in place go by their tokens", () => {
  const body = {
    attachments: [{ id: ATT, name: "x.png", mime: "image/png" }, { id: ATT2, name: "y.png", mime: "image/png", inline: true }],
    files: [{ node: "nod_1", path: "/a.txt", name: "a.txt" }, { path: "/b.txt" }, { node: "nod_1", path: "/c.txt", inline: true }],
  };
  const got = resend(last(block("Files", body), { files: [{ id: ATT, name: "x.png", mime: "image/png" }] }));
  assert.equal(got.name, "thread.send_attached");
  assert.deepEqual(got.args.attachments, [ATT, ATT2]);
  assert.deepEqual(got.args.files, [{ node: "nod_1", path: "/a.txt", name: "a.txt" }, { path: "/b.txt" }]);
  assert.equal("notes" in got.args || "refs" in got.args || "events" in got.args, false);
});

test("tags go with it, filtered as for any send", () => {
  const got = resend(last(block("Tagged", { notes: [{ anchor, text: "n" }] }), { mentions: [{ kind: "model", model: "Sonnet 5.5" }] }));
  assert.deepEqual(got.args.mentions, [{ kind: "model", model: "Sonnet 5.5" }]);
});

test("a block that says nothing goes as its words; a plain send's typed block as typed", () => {
  // An old, malformed block naming nothing: its words, else the message as it was.
  assert.deepEqual(resend(last(block("Only words", {}))), { name: "thread.send", args: { thread: "thr_1", text: "Only words" } });
  const empty = block("", {});
  assert.deepEqual(resend(last(empty)), { name: "thread.send", args: { thread: "thr_1", text: empty } });
  // The member's plain `thread.send` (`allowAttached: false`): a block in it is words, sent as they are.
  const typed = block("Typed", { notes: [{ anchor, text: "approve" }], files: [{ path: "/etc/passwd" }] });
  assert.deepEqual(resend(last(typed, { allowAttached: false })), { name: "thread.send", args: { thread: "thr_1", text: typed } });
  // No block, files of its own: its words with them.
  assert.deepEqual(resend(last("Plain", { files: [{ id: ATT, name: "x.png", mime: "image/png" }] })), { name: "thread.send_attached", args: { thread: "thr_1", text: "Plain", attachments: [ATT] } });
});

test("Resend refused: its copy in the device's queue is let go of, never left as a ghost bubble", async () => {
  const [P, M] = await loadMany(["thread/pending", "thread/moveResume"]);
  const settle = () => new Promise((r) => setTimeout(r, 0));
  const now = Date.now();
  const cmd = M.buildResendCommand("thr_1", last(block("Again", { notes: [{ anchor, text: "n" }] })), null, () => null);
  assert.equal(cmd.name, "thread.send_attached");
  const me = { kind: "member", member: "mem_me" };
  const refusals = {
    refused: [() => Promise.resolve({ ok: false, reason: "that comment is too long" }), "that comment is too long"],
    thrown: [() => Promise.reject("line gone"), "line gone"],
  };
  for (const [how, [answer, reason]] of Object.entries(refusals)) {
    const t = `t-resend-${how}`;
    const id = `cmd_resend_${how}`;
    // Drawn from the device's own copy, at the head of the idle thread's queue, while the answer is on its way.
    const local = { id, text: String(cmd.args.text), at: now, mentions: [], by: me, local: true, cmd: id, carries: true };
    const next = { id: "01HUBNEXT", text: "and one more thing", at: now + 10, mentions: [], by: me };
    assert.deepEqual(P.pendingFor(t, [], [local, next], "warm", true, now).map((x) => x.qid), [id]);
    const sent = [];
    const got = await M.sendResume(cmd, { send: (name, args) => (sent.push([name, args]), { id, answer: answer() }), droppedHere: P.droppedHere });
    assert.deepEqual(got, { ok: false, reason });
    assert.deepEqual(sent, [[cmd.name, cmd.args]]);
    await settle();
    // The device's copy rolled back while a turn of what was sent since runs: not taken for one handed to it.
    assert.deepEqual(P.pendingFor(t, [], [next], "running", false, now + 100, true, 0, "01HUBNEXT").map((x) => x.qid), ["01HUBNEXT"], how);
    await settle();
    P.forget(t);
  }
  const dropped = [];
  assert.deepEqual(await M.sendResume(cmd, { send: () => ({ id: "cmd_ok", answer: Promise.resolve({ ok: true }) }), droppedHere: (id) => dropped.push(id) }), { ok: true, reason: "" });
  assert.deepEqual(dropped, [], "taken: left to its copy");
});

test("Continue's sheet lets go of a refused resend before it asks whether the question still stands", () => {
  const src = readFileSync(new URL("../src/thread/MoveTo.tsx", import.meta.url), "utf8");
  assert.match(src, /void sendResume\(cmd, \{ send, droppedHere \}\)\.then\(\(\{ ok, reason \}\) => \{\n\s+if \(asking\(\) !== a\) return;/);
});
