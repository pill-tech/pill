// A contact's chat on their page (assistant/Approved.tsx `Thread`) kept current while it is open (M6), by its rules
// alone (assistant/logic.ts): what moves it (`contactThreadStamp`), and how a new read of its newest messages is put in
// the page (`withLatest`), and earlier ones in a page that moved meanwhile (`withEarlier`), so that nothing read is lost,
// said twice or skipped, and nothing gone from the hub stays. Then which conversations a move is in (`movedRoots`), what
// an answer that read only those says (`threadFromAnswer`'s `only`), and when it is read, a read that failed among them
// (`liveReads`), and read further back where more came in than a live read holds (`latestUnskipped`). On a real hub:
// sender-name-browser.test.mjs.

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
  // Only next to it: a send made between the two would be in neither, so its place is kept for Earlier messages.
  const next = L.withLatest(whole, read(thread("a", 101, 300, { more: true })));
  assert.deepEqual([next.more, next.cursors], [true, { a: 101 }]);
  const between = L.withEarlier(next, read(thread("a", 1, 100, { sent: [send(1, 1005, "Between")] })), next.cursors);
  assert.deepEqual([texts(between), between.more, between.cursors], [[...range("a", 1, 100), "Between", ...range("a", 101, 300)], false, {}]);
  // One piece in both, or steps of the thread's own there (nothing said here): not one skipped, so nothing to read again.
  const over = L.withLatest(whole, read(thread("a", 100, 299, { more: true })));
  assert.deepEqual([over.more, over.cursors], [false, {}]);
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

test("earlier messages of a thread gone meanwhile bring none of it back: its messages, its sends and its place", () => {
  const asked = read(thread("a", 101, 103, { more: true }), thread("b", 301, 303, { more: true }));
  const older = read(thread("a", 98, 100), thread("b", 298, 300, { more: true, sent: [send(4, 2995, "Sent on b")] }));
  assert.deepEqual([older.more, older.cursors], [true, { b: 298 }], "the premise: b has more yet");
  const gone = L.withLatest(asked, read(thread("a", 102, 104, { more: true })));
  for (const cursors of [asked.cursors, undefined]) {
    const page = L.withEarlier(gone, older, cursors);
    assert.deepEqual(texts(page), range("a", 98, 104));
    assert.deepEqual([page.more, page.cursors], [false, {}], "nothing is left to read");
  }
  // Another with more yet keeps its place, and the button.
  const both = L.withEarlier(gone, read(thread("a", 98, 100, { more: true }), thread("b", 298, 300, { more: true })), asked.cursors);
  assert.deepEqual([both.more, both.cursors], [true, { a: 98 }]);
  // Every thread of theirs gone.
  const none = L.withEarlier({ ...asked, messages: [], threads: [], cursors: {}, more: false }, older, asked.cursors);
  assert.deepEqual([none.messages, none.more, none.cursors], [[], false, {}]);
  // A page that names no threads takes all it is given, as ever.
  const flat = L.withEarlier({ messages: [], more: true }, older);
  assert.deepEqual([flat.messages.length, flat.more, flat.cursors], [7, true, { b: 298 }]);
  assert.equal(L.withEarlier({ messages: [], more: true }, { messages: [], more: true }).more, true, "nor does an answer that names none");
});

test("a thread read to its start while its earlier messages were on their way is not given its place back", () => {
  const asked = read(thread("a", 101, 103, { more: true }), thread("b", 301, 303, { more: true }));
  const settled = L.withLatest(asked, read(thread("a", 90, 103), thread("b", 301, 303, { more: true })));
  assert.deepEqual(settled.cursors, { b: 301 }, "the premise");
  const page = L.withEarlier(settled, read(thread("a", 95, 100, { more: true }), thread("b", 298, 300)), asked.cursors);
  assert.deepEqual([page.more, page.cursors], [false, {}]);
  assert.deepEqual(texts(page), [...range("a", 90, 103), ...range("b", 298, 303)]);
});

test("earlier messages read before their thread's transcript was dropped bring none of it back, and another's still go in", () => {
  const asked = read(thread("a", 301, 303, { more: true }), thread("b", 301, 303, { more: true }));
  const older = read(thread("a", 101, 300, { more: true, sent: [send(4, 2995, "Sent on a")] }), thread("b", 298, 300, { more: true }));
  const dropped = L.withLatest(asked, read(thread("a", 1, 0, { oldest_seq: null }), thread("b", 302, 304, { more: true })));
  assert.deepEqual([texts(dropped), dropped.cursors], [range("b", 301, 304), { b: 301 }], "the premise: nothing of a is left, and it is still theirs");
  const page = L.withEarlier(dropped, older, asked.cursors);
  assert.deepEqual(texts(page), range("b", 298, 304));
  assert.deepEqual([page.more, page.cursors, page.threads.map((t) => t.id)], [true, { b: 298 }, ["a", "b"]]);
  // Written in again since, and read to its new start: what is new alone.
  const again = L.withLatest(dropped, read(thread("a", 1, 2)));
  assert.deepEqual(texts(L.withEarlier(again, older, asked.cursors)).filter((t) => t.startsWith("a") || t.startsWith("Sent")), range("a", 1, 2));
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

// ------------------------------------------------------------------------------- gone from what was just read

const send = (seq, at, text) => ({ seq, at, channel: "iMessage", contact: NOOR, messages: [text] });

test("a message gone from what was just read goes; older pages read in, and what the read does not reach, stay", () => {
  const first = read(thread("a", 101, 110, { more: true, sent: [send(1, 1025, "Sent early"), send(2, 1085, "Sent late")] }));
  const page = L.withEarlier(first, read(thread("a", 91, 100, { more: true, sent: [send(0, 955, "Sent before")] })), first.cursors);
  // Read again from 106 on: 107 is gone, and the late send with it.
  const now = L.withLatest(page, read(thread("a", 106, 111, { more: true, said: (seq) => seq !== 107, sent: [] })));
  assert.deepEqual(texts(now).filter((t) => t.startsWith("a ")), [...range("a", 91, 106), ...range("a", 108, 111)]);
  assert.deepEqual(texts(now).filter((t) => t.startsWith("Sent")), ["Sent before", "Sent early"], "sends by the time the read goes back to");
  assert.deepEqual([now.more, now.cursors], [true, { a: 91 }]);
  // At the read's very edge: its first piece, and a send of that moment.
  const edge = L.withLatest(read(thread("a", 101, 110, { more: true, sent: [send(1, 1059, "Before"), send(2, 1060, "At")] })), read(thread("a", 106, 110, { more: true, said: (seq) => seq > 106 })));
  assert.deepEqual(texts(edge), [...range("a", 101, 105), "Before", ...range("a", 107, 110)]);
});

test("a thread read to its start holds all there is of it: everything else of it goes, and Earlier messages with it", () => {
  const page = read(thread("a", 101, 105, { more: true, sent: [send(1, 1025, "Sent")] }), thread("b", 1, 2));
  const now = L.withLatest(page, read(thread("a", 104, 105), thread("b", 1, 2)));
  assert.deepEqual(texts(now), ["b 1", "b 2", "a 104", "a 105"]);
  assert.deepEqual([now.more, now.cursors, now.newest], [false, {}, { a: 105, b: 2 }]);
  // Nothing left in it at all, then something new from its first number: not taken for a skip.
  const empty = L.withLatest(now, read(thread("a", 1, 0), thread("b", 1, 2)));
  assert.deepEqual([texts(empty), empty.newest], [["b 1", "b 2"], { b: 2 }]);
});

test("a thread no longer theirs goes with its messages, its sends and its place; a read that says no time leaves its sends", () => {
  const page = read(thread("a", 101, 102, { more: true }), thread("b", 301, 302, { more: true, sent: [send(9, 3015, "On b")] }));
  const now = L.withLatest(page, read(thread("a", 101, 102, { more: true })));
  assert.deepEqual([texts(now), now.cursors, now.newest, now.threads.map((t) => t.id)], [["a 101", "a 102"], { a: 101 }, { a: 102 }, ["a"]]);
  const untimed = read({ ...thread("a", 101, 102, { more: true }), pieces: [{ seq: 101, entry: null }] });
  assert.deepEqual(untimed.covers, { a: { seq: 101, sentAt: null } });
  assert.ok(texts(L.withLatest(read(thread("a", 101, 102, { more: true, sent: [send(1, 1015, "Kept")] })), untimed)).includes("Kept"));
});

// ------------------------------------------------------------------------------- only what moved

test("read for one thread alone: the others are as they were, never by the sends the hub lists of them all the same", () => {
  const page = read(thread("a", 101, 103, { more: true, sent: [send(5, 1025, "On a")] }), thread("b", 301, 303, { more: true, sent: [send(6, 3025, "On b")] }));
  // As the hub answers `before: { a }` (assistant.rs): b with no pieces, no more, and every send it ever made.
  const answer = { contact: NOOR, view: "messages", threads: [thread("a", 103, 104, { more: true }), thread("b", 1, 0, { oldest_seq: null, running: true, sent: [send(2, 15, "Long ago on b"), send(6, 3025, "On b")] })] };
  const latest = L.threadFromAnswer(answer, "messages", L.LIVE_LIMIT, { contact: NOOR, owner: false }, ["a"]);
  assert.deepEqual([texts(latest), latest.cursors, latest.newest, Object.keys(latest.covers)], [["a 103", "a 104"], { a: 103 }, { a: 104 }, ["a"]]);
  const now = L.withLatest(page, latest);
  assert.deepEqual(texts(now), ["a 101", "a 102", "On a", "a 103", "a 104", "b 301", "b 302", "On b", "b 303"]);
  assert.deepEqual([now.cursors, now.newest], [{ a: 101, b: 301 }, { a: 104, b: 303 }]);
  assert.equal(now.threads.find((t) => t.id === "b").running, true, "how each is now is taken all the same");
  // With their agent too, whose answer gives no sends.
  const agent = L.threadFromAnswer({ threads: answer.threads.map(({ sent, ...t }) => t) }, "agent", 50, { contact: NOOR, owner: false }, ["a"]);
  assert.deepEqual([Object.keys(agent.covers), agent.covers.a.sentAt], [["a"], null]);
});

test("read for some alone, a hub that says no sends of the others: as one that lists them; none of those still there: how the rest are now", () => {
  const { sent: _, ...unread } = thread("b", 1, 0, { oldest_seq: null, running: true });
  const only = (threads, ids) => L.threadFromAnswer({ contact: NOOR, view: "messages", threads }, "messages", L.LIVE_LIMIT, { contact: NOOR, owner: false }, ids);
  const a = thread("a", 103, 104, { more: true, sent: [] });
  // Its own words are never the chat's, though it is said to have sent nothing: `sent` is there for the one read.
  a.pieces.push({ seq: 105, at: 1050, entry: { kind: "text", text: "Thinking" } });
  const latest = only([a, unread], ["a"]);
  assert.deepEqual(latest, only([a, { ...unread, sent: [send(2, 15, "Long ago on b")] }], ["a"]), "the same from either hub");
  assert.deepEqual([texts(latest), Object.keys(latest.covers)], [["a 103", "a 104"], ["a"]]);
  const page = read(thread("a", 101, 103, { more: true, sent: [send(5, 1025, "On a")] }), thread("b", 301, 303, { more: true, sent: [send(6, 3025, "On b")] }));
  assert.deepEqual(texts(L.withLatest(page, latest)), ["a 101", "a 102", "On a", "a 103", "a 104", "b 301", "b 302", "On b", "b 303"]);
  // a was taken off just now: asked for, and not there.
  for (const rest of [unread, { ...unread, sent: [send(6, 3025, "On b")] }]) {
    const none = only([rest], ["a"]);
    assert.deepEqual({ ...none, threads: none.threads.map((t) => t.id) }, { messages: [], more: false, threads: ["b"], cursors: {}, newest: {}, covers: {} });
    const now = L.withLatest(page, none);
    assert.deepEqual([texts(now), now.more, now.cursors, now.newest], [["b 301", "b 302", "On b", "b 303"], true, { b: 301 }, { b: 303 }]);
  }
});

test("a read's sends go back to the time it says, before its first piece; an older hub's, to that piece", () => {
  const page = read(thread("a", 101, 110, { more: true, sent: [send(1, 1025, "Before"), send(2, 1045, "Gone"), send(3, 1055, "Kept")] }));
  const again = { more: true, sent: [send(3, 1055, "Kept")] };
  const now = read(thread("a", 106, 111, { ...again, sent_from: 1040 }));
  assert.deepEqual(now.covers, { a: { seq: 106, sentAt: 1040 } });
  const sends = (p) => texts(p).filter((t) => !t.startsWith("a "));
  assert.deepEqual(sends(L.withLatest(page, now)), ["Before", "Kept"], "one it would hold and does not is gone");
  // At that very time it is held; from an older hub nothing before its first piece is said to be gone.
  assert.deepEqual(sends(L.withLatest(page, read(thread("a", 106, 111, { ...again, sent_from: 1045 })))), ["Before", "Kept"]);
  assert.deepEqual(sends(L.withLatest(page, read(thread("a", 106, 111, { ...again, sent_from: 1046 })))), ["Before", "Gone", "Kept"]);
  const old = read(thread("a", 106, 111, again));
  assert.deepEqual([old.covers, sends(L.withLatest(page, old))], [{ a: { seq: 106, sentAt: 1060 } }, ["Before", "Gone", "Kept"]]);
  // With no sends given it says nothing of them, whatever time it names.
  const { sent: _, ...bare } = thread("a", 106, 111, { more: true, sent_from: 1040 });
  assert.equal(L.threadFromAnswer({ threads: [bare] }, "agent").covers.a.sentAt, null);
});

test("more came in than one live read holds: what it skips is still to be read, and nothing before it goes", () => {
  assert.ok(L.LIVE_LIMIT >= 40 && L.LIVE_LIMIT <= 50 && L.THREAD_LIMIT === 200);
  const page = read(thread("a", 1, 100), thread("b", 1, 3));
  const answer = { threads: [thread("a", 201, 250, { more: true }), thread("b", 1, 0, { oldest_seq: null })] };
  const late = L.withLatest(page, L.threadFromAnswer(answer, "messages", L.LIVE_LIMIT, { contact: NOOR, owner: false }, ["a"]));
  assert.deepEqual([late.more, late.cursors, late.messages.length], [true, { a: 201 }, 153]);
  const filled = L.withEarlier(late, read(thread("a", 1, 200)), late.cursors);
  assert.deepEqual([texts(filled).filter((t) => t.startsWith("a")), filled.more], [range("a", 1, 250), false]);
});

test("which conversations a move is in: its own, or for a helper the one it comes of; all of them where that is not known", () => {
  const moves = (...threads) => L.contactThreadMoves(threads, NOOR, "messages");
  const a = row("thr_a");
  const b = row("thr_b");
  const helper = row("thr_h", { parent: { thread: "thr_a" }, origin: { kind: "member" } });
  // Tagged for them, as the hub makes one: still no conversation of its own, whatever its tag.
  const under = row("thr_h2", { origin: { kind: "thread", thread: "thr_h" }, assistant: tag(NOOR) });
  const lost = row("thr_x", { parent: { thread: "thr_gone" }, assistant: tag(NOOR) });
  const was = moves(a, b, helper, under, lost);
  assert.deepEqual(was.map((m) => [m.id, m.root]), [["thr_a", "thr_a"], ["thr_b", "thr_b"], ["thr_h", "thr_a"], ["thr_h2", "thr_a"], ["thr_x", null]]);
  const roots = (now) => {
    const r = L.movedRoots(was, now);
    return r && [...r].sort();
  };
  const at = { last_at: 101 };
  assert.deepEqual(roots(was), []);
  assert.deepEqual(roots(moves({ ...a, ...at }, b, helper, under, lost)), ["thr_a"]);
  assert.deepEqual(roots(moves(a, b, helper, { ...under, ...at }, lost)), ["thr_a"], "a helper's helper");
  assert.deepEqual(roots(moves({ ...a, ...at }, { ...b, ...at }, { ...helper, ...at }, under, lost)), ["thr_a", "thr_b"]);
  assert.equal(roots(moves(a, b, helper, under, { ...lost, ...at })), null, "what began it is not held");
  assert.equal(roots(moves(a, b, helper, under, lost, row("thr_c"))), null, "one begun");
  assert.equal(roots(moves(a, helper, under, lost)), null, "one gone");
  assert.equal(roots(moves(a, row("thr_c"), helper, under, lost)), null, "one for another");
  // A loop has no way up; the owner's own thread is his, whatever began it.
  assert.deepEqual(moves(row("thr_a", { parent: { thread: "thr_h" } }), helper).map((m) => m.root), [null, null]);
  assert.deepEqual(L.contactThreadMoves([row("thr_own", { parent: { thread: "thr_z" }, origin: { kind: "member" } })], OWNER, "messages", "thr_own").map((m) => m.root), ["thr_own"]);
  assert.equal(L.stampOf(was), L.contactThreadStamp([a, b, helper, under, lost], NOOR, "messages"));
});

// ------------------------------------------------------------------------------- when it is read

/** `liveReads` on a clock of the test's own: each read asked, answered as the test says. */
function reader(t, { online = true } = {}) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const on = { online, asked: [], took: [], failed: 0 };
  const waiting = [];
  const live = L.liveReads({
    read: (only) => (on.asked.push(only), new Promise((yes, no) => waiting.push({ yes, no }))),
    took: (page) => on.took.push(page),
    failed: () => on.failed++,
    online: () => on.online,
  });
  const settle = () => new Promise((r) => setImmediate(r));
  return {
    live, on,
    after: (ms) => t.mock.timers.tick(ms),
    answer: (page = "page") => (waiting.shift().yes(page), settle()),
    fail: () => (waiting.shift().no(new Error("no")), settle()),
  };
}
const RETRIES = [1_000, 2_000, 4_000, 8_000];

test("as it opens it is read whole at once; then what moved alone, once for what moves together, one read at a time", async (t) => {
  const r = reader(t);
  r.live.open();
  assert.deepEqual(r.on.asked, [null]);
  await r.answer("first");
  r.live.moved(new Set(["a"]));
  r.live.moved(new Set(["b"]));
  r.after(L.LIVE_MS - 1);
  assert.equal(r.on.asked.length, 1);
  r.after(1);
  assert.deepEqual(r.on.asked[1], ["a", "b"]);
  // Meanwhile: added up for the next, which waits for this one.
  r.live.moved(new Set(["c"]));
  r.live.moved(new Set(["a"]));
  r.after(10_000);
  assert.equal(r.on.asked.length, 2);
  await r.answer("second");
  r.after(L.LIVE_MS);
  assert.deepEqual(r.on.asked[2], ["c", "a"]);
  // One begun among them: all, whatever else moves before or after.
  r.live.moved(new Set(["a"]));
  r.live.moved(null);
  r.live.moved(new Set(["b"]));
  await r.answer("third");
  r.after(L.LIVE_MS);
  assert.deepEqual([r.on.asked[3], r.on.asked.length], [null, 4]);
  await r.answer("fourth");
  r.after(60_000);
  assert.deepEqual([r.on.took, r.on.asked.length, r.on.failed], [["first", "second", "third", "fourth"], 4, 0], "nothing moved: nothing read");
});

test("a read that failed is asked again of every thread, ever further apart, a few times; one that comes through ends it", async (t) => {
  assert.deepEqual(L.LIVE_RETRY_MS, RETRIES);
  const r = reader(t);
  r.live.open();
  await r.answer();
  r.live.moved(new Set(["a"]));
  r.after(L.LIVE_MS);
  for (const [i, wait] of RETRIES.entries()) {
    await r.fail();
    r.after(wait - 1);
    assert.equal(r.on.asked.length, 2 + i, `not before ${wait}ms`);
    r.after(1);
    assert.deepEqual([r.on.asked.length, r.on.asked.at(-1)], [3 + i, null]);
  }
  await r.fail();
  r.after(600_000);
  assert.deepEqual([r.on.asked.length, r.on.failed], [6, 5], "then no more by itself");
  // The next move has tries of its own, and still asks for all of them: what failed is owed.
  r.live.moved(new Set(["b"]));
  r.after(L.LIVE_MS);
  assert.equal(r.on.asked.at(-1), null);
  await r.fail();
  r.after(RETRIES[0]);
  assert.equal(r.on.asked.length, 8);
  await r.answer();
  r.after(600_000);
  assert.equal(r.on.asked.length, 8);
  // From the start again, the next time one fails.
  r.live.moved(new Set(["b"]));
  r.after(L.LIVE_MS);
  assert.deepEqual(r.on.asked.at(-1), ["b"]);
  await r.fail();
  r.after(RETRIES[0]);
  assert.equal(r.on.asked.length, 10);
});

test("something moved while a read failed: read for it soon, not at the next try; the first read is asked again too", async (t) => {
  const r = reader(t);
  r.live.open();
  await r.fail();
  r.after(RETRIES[0]);
  assert.equal(r.on.asked.length, 2, "the first read");
  r.live.moved(new Set(["a"]));
  await r.fail();
  r.after(L.LIVE_MS);
  assert.deepEqual([r.on.asked.length, r.on.asked[2]], [3, null]);
  await r.fail();
  // Waiting for a try as one moves: that read is the try.
  r.live.moved(new Set(["a"]));
  r.after(L.LIVE_MS);
  assert.equal(r.on.asked.length, 4);
  await r.answer();
  r.after(600_000);
  assert.equal(r.on.asked.length, 4);
});

test("never asked again while the line is down; as it is back, at once where a read failed, and only there", async (t) => {
  const r = reader(t);
  r.live.open();
  await r.answer();
  r.live.lineBack();
  r.after(600_000);
  assert.equal(r.on.asked.length, 1, "nothing failed");
  r.on.online = false;
  r.live.moved(new Set(["a"]));
  r.after(L.LIVE_MS);
  await r.fail();
  r.after(600_000);
  assert.equal(r.on.asked.length, 2, "down: no try");
  r.on.online = true;
  r.live.lineBack();
  r.after(L.LIVE_MS);
  assert.deepEqual([r.on.asked.length, r.on.asked[2]], [3, null]);
  // Down again between a failure and its try; back, with every try to come.
  await r.fail();
  r.on.online = false;
  r.after(600_000);
  assert.equal(r.on.asked.length, 3);
  r.on.online = true;
  r.live.lineBack();
  r.after(L.LIVE_MS);
  for (const wait of RETRIES) {
    await r.fail();
    r.after(wait);
  }
  assert.equal(r.on.asked.length, 8);
});

test("another chat opened, or this one left: what was under way is dropped, its tries too", async (t) => {
  const r = reader(t);
  r.live.open();
  const first = r.live.opening();
  r.live.moved(new Set(["a"]));
  r.live.open();
  assert.notEqual(r.live.opening(), first);
  await r.answer("old");
  assert.deepEqual([r.on.took, r.on.asked], [[], [null, null]]);
  await r.fail();
  r.live.close();
  r.live.lineBack();
  r.after(600_000);
  assert.deepEqual([r.on.asked.length, r.on.failed], [2, 1]);
});

// ------------------------------------------------------------------------------- more came in than a live read holds

/** How far before a page's first piece its sends go, on the hub below (assistant.rs `SENT_SKEW_MS`), in its own ticks. */
const SKEW = 5;

/**
 * An open chat as Approved.tsx keeps it, on a hub that answers as assistant.rs does: `limit` pieces of each thread
 * asked for with its sends from `SKEW` before the first, and of the others neither. `older`: a hub from before that,
 * its sends from the first piece on, and of the others every one they ever made. `fails`: which reads are refused.
 */
function openChat(t, names, { older = false } = {}) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const hub = Object.fromEntries(names.map((id) => [id, { pieces: [], sent: [] }]));
  let clock = 0;
  const on = { page: null, asked: [], online: true, fails: () => false, slow: null };
  const add = (id, entry) => hub[id].pieces.push({ seq: hub[id].pieces.length + 1, at: ++clock, entry });
  const answer = ({ before, limit }) => ({
    contact: NOOR, view: "messages",
    threads: Object.entries(hub).map(([id, { pieces, sent }], i) => {
      const asked = !before || id in before;
      const got = asked ? pieces.filter((p) => !before || p.seq < before[id]).slice(-limit) : [];
      const more = got.length >= limit;
      const from = more ? got[0].at - (older ? 0 : SKEW) : 0;
      return { thread: id, origin: "channel", line: "iMessage", state: "asleep", current: true, created_rev: 10 + i, last_line: String(pieces.length), pieces: got, more, oldest_seq: got[0]?.seq ?? null, ...(asked || older ? { sent: sent.filter((x) => x.at >= from) } : {}), ...(more && !older ? { sent_from: from } : {}) };
    }),
  });
  const read = async (only, limit) => {
    const ask = { only, limit };
    on.asked.push(ask);
    if (on.fails(ask)) throw new Error("the line dropped");
    const got = answer({ limit, ...(only ? { before: Object.fromEntries(only.map((id) => [id, Number.MAX_SAFE_INTEGER])) } : {}) });
    if (on.slow) await on.slow;
    return L.threadFromAnswer(got, "messages", limit, { contact: NOOR, owner: false }, only ?? undefined);
  };
  const put = (p) => void (on.page = on.page ? L.withLatest(on.page, p) : p);
  const live = L.liveReads({
    read: (only) => {
      if (!on.page) return read(null, L.THREAD_LIMIT);
      const mine = live.opening();
      return L.latestUnskipped({ only, read, held: () => (mine === live.opening() ? on.page : null), put });
    },
    took: put,
    failed: () => {},
    online: () => on.online,
  });
  /** Earlier messages pressed: read from the page's cursors and put in it. */
  const earlier = async () => {
    const asked = on.page.cursors;
    const older = L.threadFromAnswer(answer({ before: asked, limit: L.THREAD_LIMIT }), "messages", L.THREAD_LIMIT, { contact: NOOR, owner: false }, Object.keys(asked));
    on.page = L.withEarlier(on.page, older, asked);
  };
  const settle = async () => {
    for (let i = 0; i < 5; i++) await new Promise((r) => setImmediate(r));
  };
  return {
    on, live, settle, read, earlier,
    begin: (id) => (hub[id] = { pieces: [], sent: [] }),
    says: (id, text) => add(id, { kind: "message", from: { kind: "contact", contact: NOOR }, via: "iMessage", text }),
    works: (id, n) => { for (let i = 0; i < n; i++) add(id, { kind: "text", text: "..." }); },
    sends: (id, text) => hub[id].sent.push(send(1_000 + clock, ++clock, text)),
    /** The hub's clock goes on, and nothing is said. */
    passes: (n) => void (clock += n),
    /** Time goes by, and whatever is read in it is answered. */
    after: async (ms) => (t.mock.timers.tick(ms), settle()),
    shown: () => texts(on.page),
    asks: () => on.asked.splice(0).map(({ only, limit }) => [only, limit]),
  };
}
const opened = (t, ...names) => openedOn(t, {}, ...names);
const openedOn = async (t, hub, ...names) => {
  const c = openChat(t, names, hub);
  for (const id of names) c.says(id, `${id} first`);
  c.live.open();
  await c.settle();
  assert.deepEqual([c.asks(), c.shown()], [[[null, 200]], names.map((id) => `${id} first`)]);
  return c;
};

test("51 to 199 pieces came in while a read failed: the next one through goes back to all of them, once", async (t) => {
  for (const n of [51, 120, 199]) {
    await t.test(`${n} pieces`, async (t) => {
      const c = await opened(t, "a");
      c.on.fails = () => true;
      c.says("a", "Are you there?");
      c.live.moved(new Set(["a"]));
      await c.after(L.LIVE_MS);
      c.sends("a", "On my way");
      c.works("a", n - 1);
      c.on.fails = () => false;
      c.asks();
      await c.after(RETRIES[0]);
      assert.deepEqual(c.shown(), ["a first", "Are you there?", "On my way"]);
      assert.deepEqual([c.on.page.more, c.on.page.cursors, c.on.page.newest], [false, {}, { a: n + 1 }]);
      assert.deepEqual(c.asks(), [[null, 50], [["a"], 200]]);
      await c.after(600_000);
      assert.deepEqual(c.asks(), [], "nothing more to read");
    });
  }
});

test("as many came in while the line was down and no read had failed: the same, of the thread that moved", async (t) => {
  for (const n of [49, 50, 51, 199]) {
    await t.test(`${n} pieces`, async (t) => {
      const c = await opened(t, "a", "b");
      c.on.online = false;
      c.says("a", "Are you there?");
      c.works("a", n - 1);
      c.on.online = true;
      c.live.lineBack();
      await c.after(600_000);
      assert.deepEqual(c.asks(), [], "nothing was owed");
      c.live.moved(new Set(["a"]));
      await c.after(L.LIVE_MS);
      assert.deepEqual(c.shown(), ["a first", "b first", "Are you there?"]);
      // With 49, the fiftieth read is one read before: a live read is enough.
      assert.deepEqual(c.asks(), n === 49 ? [[["a"], 50]] : [[["a"], 50], [["a"], 200]]);
      assert.deepEqual(c.on.page.cursors, {});
    });
  }
});

test("a send made just before exactly as many pieces as a live read holds is shown: read back to the one before it, once", async (t) => {
  for (const older of [false, true]) {
    for (const n of [49, 50]) {
      await t.test(`${n} pieces, ${older ? "an older hub" : "this one"}`, async (t) => {
        const c = await openedOn(t, { older }, "a");
        // Longer before them than the clocks may disagree, so no live read that begins at the next piece gives it.
        c.sends("a", "On my way");
        c.passes(SKEW * 10);
        c.works("a", n);
        c.live.moved(new Set(["a"]));
        await c.after(L.LIVE_MS);
        assert.deepEqual(c.shown(), ["a first", "On my way"]);
        assert.deepEqual(c.asks(), n === 49 ? [[["a"], 50]] : [[["a"], 50], [["a"], 200]]);
        assert.deepEqual([c.on.page.more, c.on.page.cursors, c.on.page.newest], [false, {}, { a: n + 1 }]);
      });
    }
  }
});

test("a send made just before exactly 200 pieces is behind Earlier messages, never lost", async (t) => {
  const c = await opened(t, "a");
  c.sends("a", "On my way");
  c.passes(SKEW * 10);
  c.works("a", 200);
  c.live.moved(new Set(["a"]));
  await c.after(L.LIVE_MS);
  assert.deepEqual(c.asks(), [[["a"], 50], [["a"], 200]]);
  assert.deepEqual([c.shown(), c.on.page.more, c.on.page.cursors], [["a first"], true, { a: 2 }]);
  await c.earlier();
  assert.deepEqual([c.shown(), c.on.page.more, c.on.page.cursors], [["a first", "On my way"], false, {}]);
});

test("one thread skips and another does not: the other's is shown at once, and stays if the fuller read fails; the next try finds the same skipped", async (t) => {
  const c = await opened(t, "a", "b");
  c.says("a", "Are you there?");
  c.works("a", 120);
  c.says("b", "And me?");
  let answered;
  c.on.fails = ({ limit }) => limit === 200;
  c.live.moved(new Set(["a", "b"]));
  await c.after(L.LIVE_MS);
  assert.deepEqual(c.shown(), ["a first", "b first", "And me?"]);
  assert.deepEqual([c.on.page.newest, c.on.page.cursors, c.on.page.more], [{ a: 1, b: 2 }, {}, false], "its place in the skipped one is as it was");
  assert.equal(c.on.page.threads.find((x) => x.id === "a").last_line, "122", "how it is now is said all the same");
  assert.deepEqual(c.asks(), [[["a", "b"], 50], [["a"], 200]]);
  c.on.fails = () => false;
  // Held on its way: what moves meanwhile waits for it, as for any read.
  c.on.slow = new Promise((ok) => (answered = ok));
  await c.after(RETRIES[0]);
  c.live.moved(new Set(["b"]));
  await c.after(10_000);
  assert.deepEqual(c.asks(), [[null, 50]]);
  answered();
  await c.settle();
  assert.deepEqual(c.shown(), ["a first", "b first", "Are you there?", "And me?"]);
  assert.deepEqual([c.on.page.newest, c.on.page.cursors], [{ a: 122, b: 2 }, {}]);
  await c.after(L.LIVE_MS);
  assert.deepEqual(c.asks(), [[["a"], 200], [["b"], 50]]);
});

test("the line drops between a live read and the fuller one: it is read as the line comes back", async (t) => {
  const c = await opened(t, "a");
  c.says("a", "Are you there?");
  c.works("a", 60);
  c.on.fails = ({ limit }) => limit === 200 && !(c.on.online = false);
  c.live.moved(new Set(["a"]));
  await c.after(L.LIVE_MS);
  await c.after(600_000);
  assert.deepEqual([c.asks(), c.shown()], [[[["a"], 50], [["a"], 200]], ["a first"]]);
  c.on.fails = () => false;
  c.on.online = true;
  c.live.lineBack();
  await c.after(L.LIVE_MS);
  assert.deepEqual([c.asks(), c.shown()], [[[null, 50], [["a"], 200]], ["a first", "Are you there?"]]);
});

test("more than 200 came in: read back once and no further; the rest is behind Earlier messages", async (t) => {
  const c = await opened(t, "a");
  c.says("a", "Are you there?");
  c.works("a", 300);
  c.says("a", "Hello?");
  c.live.moved(new Set(["a"]));
  await c.after(L.LIVE_MS);
  await c.after(600_000);
  assert.deepEqual(c.asks(), [[["a"], 50], [["a"], 200]]);
  assert.deepEqual([c.shown(), c.on.page.more, c.on.page.cursors], [["a first", "Hello?"], true, { a: 104 }]);
  // The next one in is read as ever, and the place Earlier messages goes on from stays.
  c.says("a", "Never mind");
  c.live.moved(new Set(["a"]));
  await c.after(L.LIVE_MS);
  assert.deepEqual([c.asks(), c.shown().at(-1), c.on.page.cursors], [[[["a"], 50]], "Never mind", { a: 104 }]);
});

test("a conversation begun meanwhile is read from as far back; one read empty before, too", async (t) => {
  const c = openChat(t, ["a", "empty"]);
  c.says("a", "a first");
  c.live.open();
  await c.settle();
  c.asks();
  c.begin("c");
  for (const id of ["c", "empty"]) {
    c.says(id, `${id} begins`);
    c.works(id, 120);
  }
  c.live.moved(null);
  await c.after(L.LIVE_MS);
  assert.deepEqual([c.shown(), c.on.page.cursors], [["a first", "c begins", "empty begins"], {}]);
  assert.deepEqual(c.asks(), [[null, 50], [["empty", "c"], 200]]);
});

test("another chat opened before a live read is answered: nothing more is read of the one before, nor put in this one", async (t) => {
  const c = await opened(t, "a");
  c.says("a", "Are you there?");
  c.works("a", 120);
  let answered;
  c.on.slow = new Promise((ok) => (answered = ok));
  c.live.moved(new Set(["a"]));
  await c.after(L.LIVE_MS);
  // The next one's own first read, never answered here.
  c.on.slow = new Promise(() => {});
  c.on.page = null;
  c.live.open();
  answered();
  await c.settle();
  assert.deepEqual([c.asks(), c.on.page], [[[["a"], 50], [null, 200]], null]);
});
