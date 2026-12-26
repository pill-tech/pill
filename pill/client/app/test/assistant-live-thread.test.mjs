// A contact's chat on their page (assistant/Approved.tsx `Thread`) kept current while it is open (M6), by its rules
// alone (assistant/logic.ts): what moves it (`contactThreadStamp`), and how a new read of its newest messages is put in
// the page (`withLatest`), and earlier ones in a page that moved meanwhile (`withEarlier`), so that nothing read is lost,
// said twice or skipped. On a real hub: sender-name-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const L = await load("assistant/logic");
const NOOR = "ctc_noor";
const OWNER = "ctc_owner";

/** The hub's answer for one thread: its pieces `from` to `to`, of which each `said` is a message and the rest its own steps. */
const thread = (id, from, to, { more = false, said = () => true, sent = [], ...row } = {}) => ({
  thread: id, origin: "channel", line: "iMessage", state: "asleep", current: true, created_rev: 10, more, oldest_seq: from,
  pieces: Array.from({ length: to - from + 1 }, (_, i) => from + i).map((seq) => ({ seq, at: seq * 10, entry: said(seq) ? { kind: "message", from: { kind: "contact", contact: NOOR }, via: "iMessage", text: `${id} ${seq}` } : { kind: "action", label: "Step", state: "done" } })),
  sent, ...row,
});
const read = (...threads) => L.threadFromAnswer({ contact: NOOR, view: "messages", threads }, "messages", 200, { contact: NOOR, owner: false });
const texts = (page) => page.messages.map((m) => m.text);
const range = (id, from, to) => Array.from({ length: to - from + 1 }, (_, i) => `${id} ${from + i}`);

test("what came in is put in the page: the earlier messages read in stay, each once, in time, and the threads as they are now", () => {
  const first = read(thread("a", 101, 103, { more: true }));
  const page = L.withEarlier(first, read(thread("a", 98, 100, { more: true })), first.cursors);
  const now = L.withLatest(page, read(thread("a", 102, 105, { more: true, state: "running", running: true, last_line: "a 105", sent: [{ seq: 7, at: 1045, channel: "iMessage", contact: NOOR, messages: ["On it"] }] })));
  assert.deepEqual(texts(now), [...range("a", 98, 104), "On it", "a 105"]);
  assert.deepEqual([now.more, now.cursors], [true, { a: 98 }], "Earlier messages goes on from where it had got to");
  assert.deepEqual([now.threads.length, now.threads[0].running, now.threads[0].last_line], [1, true, "a 105"]);
  // The same message is the very same one, so its line is not drawn again; one that changed is as just read.
  assert.equal(now.messages.find((m) => m.seq === 102), page.messages.find((m) => m.seq === 102));
  const other = read(thread("a", 102, 105, { more: true }));
  other.messages[0].text = "a 102, mended";
  assert.equal(L.withLatest(now, other).messages.find((m) => m.seq === 102 && m.thread === "a").text, "a 102, mended");
  assert.deepEqual(texts(page), range("a", 98, 103), "the page it was put in is as it was");
});

test("a thread read to its start is never read again for what comes in; one new to the page starts at its own cursor", () => {
  const whole = read(thread("a", 1, 150));
  assert.deepEqual([whole.more, whole.cursors], [false, {}]);
  // It outgrew one read: the newest 200 no longer hold its first ones, which the page does.
  const grown = L.withLatest(whole, read(thread("a", 5, 204, { more: true })));
  assert.deepEqual([grown.more, grown.cursors, grown.messages.length], [false, {}, 204]);
  const begun = L.withLatest(grown, read(thread("a", 5, 204, { more: true }), thread("b", 301, 500, { more: true, created_rev: 20 })));
  assert.deepEqual([begun.more, begun.cursors], [true, { b: 301 }]);
  assert.deepEqual(begun.threads.map((t) => t.id), ["b", "a"]);
});

test("a read that does not reach back into the page (a device long asleep) leaves what came between to be read, never skipped", () => {
  const whole = read(thread("a", 1, 100));
  const late = L.withLatest(whole, read(thread("a", 301, 500, { more: true })));
  assert.deepEqual([late.more, late.cursors], [true, { a: 301 }]);
  const filled = L.withEarlier(late, read(thread("a", 101, 300, { more: true })), late.cursors);
  assert.deepEqual(texts(filled), range("a", 1, 500));
  // Next to it, or steps of the thread's own between (nothing said here): not one skipped, so nothing to read again.
  assert.deepEqual(L.withLatest(whole, read(thread("a", 101, 300, { more: true }))).cursors, {});
  const quiet = read(thread("a", 1, 100, { said: (seq) => seq < 5 }));
  assert.deepEqual(L.withLatest(quiet, read(thread("a", 90, 289, { more: true, said: (seq) => seq > 280 }))).cursors, {});
});

test("earlier messages that come once the page has moved on go in it as it is, and no thread loses its place", () => {
  const asked = read(thread("a", 101, 103, { more: true }));
  const moved = L.withLatest(asked, read(thread("a", 102, 104, { more: true }), thread("b", 301, 303, { more: true })));
  const page = L.withEarlier(moved, read(thread("a", 98, 100)), asked.cursors);
  assert.deepEqual(texts(page).filter((t) => t.startsWith("a")), range("a", 98, 104));
  assert.deepEqual([page.more, page.cursors], [true, { b: 301 }], "the thread begun meanwhile still has its own to read");
  // Two presses at once: the one answered last never takes the place back.
  const once = L.withEarlier(asked, read(thread("a", 98, 100, { more: true })), asked.cursors);
  assert.deepEqual(L.withEarlier(once, read(thread("a", 98, 100, { more: true })), asked.cursors).cursors, { a: 98 });
});

test("a flat list (no threads named) is put in too, and says nothing of where it stands", () => {
  const flat = (...seqs) => ({ messages: seqs.map((seq) => ({ seq, at: seq, from: "them", text: `m${seq}` })), more: true });
  const page = L.withLatest({ ...flat(1, 2), more: false }, flat(2, 3));
  assert.deepEqual([texts(page), page.more, page.cursors], [["m1", "m2", "m3"], false, undefined]);
});

const row = (id, extra = {}) => ({ id, rev: 5, last_at: 100, last_seq: 3, state: "asleep", origin: { kind: "channel", channel: "iMessage", contact: NOOR }, ...extra });
const tag = (contact_id, agent = false) => ({ session_context: "message_assistant", contact_id, agent });

test("what moves a contact's chat: a message, a turn, a settle, a thread begun, of theirs alone", () => {
  const stamp = (threads, view = "messages") => L.contactThreadStamp(threads, NOOR, view);
  const mine = row("thr_a");
  const others = [row("thr_sam", { origin: { kind: "channel", contact: "ctc_sam" } }), row("thr_run", { origin: { kind: "routine" }, assistant: tag(NOOR) })];
  const was = stamp([mine, ...others]);
  for (const [what, change] of [["a message", { last_at: 101 }], ["two in one moment", { last_seq: 4 }], ["a turn", { state: "running" }], ["a turn, by its mark", { turn: "trn_1" }], ["its row", { rev: 6 }], ["settled", { state: "archived" }]])
    assert.notEqual(stamp([row("thr_a", change), ...others]), was, what);
  assert.notEqual(stamp([mine, row("thr_b"), ...others]), was, "a thread begun");
  // Someone else's, a routine's, the order the rows come in, one listed twice, and what a row says of nothing said.
  assert.equal(stamp([{ ...others[1], last_at: 999 }, { ...others[0], last_at: 999 }, mine, { ...mine, title: "Dinner" }]), was);
  assert.equal(stamp([]), "");
});

test("the helpers a conversation began move it, and theirs in turn; its agent's sessions move the Agent view alone", () => {
  const helper = row("thr_h", { parent: { thread: "thr_a" }, origin: { kind: "member" } });
  const under = row("thr_h2", { origin: { kind: "thread", thread: "thr_h" } });
  const agent = row("thr_g", { origin: { kind: "member" }, assistant: tag(NOOR, true) });
  const work = row("thr_w", { parent: { thread: "thr_a" }, origin: { kind: "member" }, project: "prj_x" });
  const all = [row("thr_a"), helper, under, agent, work];
  const ids = (view) => L.contactThreadStamp(all, NOOR, view).split("\n").map((l) => l.split(":")[0]);
  assert.deepEqual(ids("messages"), ["thr_a", "thr_h", "thr_h2"]);
  assert.deepEqual(ids("agent"), ["thr_g"]);
  // A loop in what began what ends.
  const loop = [row("thr_a", { parent: { thread: "thr_h" } }), helper];
  assert.deepEqual(L.contactThreadStamp(loop, NOOR, "messages").split("\n").length, 2);
});

test("the owner's own assistant thread is his, tagged or not; and no one else's", () => {
  const own = row("thr_own", { origin: { kind: "member" } });
  assert.match(L.contactThreadStamp([own], OWNER, "messages", "thr_own"), /^thr_own:/);
  assert.equal(L.contactThreadStamp([own], OWNER, "agent", "thr_own"), "");
  assert.equal(L.contactThreadStamp([own], NOOR, "messages", null), "");
});
