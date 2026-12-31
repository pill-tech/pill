// The hub's, routines', views' and other agents' queued messages (thread/pending.ts `inlinePendingFor`): drawn in the
// thread as the quiet rows their transcript copies will be, never in the composer's Queued strip: while the thread
// waits for a slot, beside the member's own queued messages, and through the hop from the queue to the turn that takes
// them, each drawn once, until its copy comes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "./ts.mjs";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const [pending, order, back, B] = await loadMany(["thread/pending", "thread/queuedOrder", "thread/takeBack", "thread/peerConsultBlocks"]);
const J = JSON.stringify;
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const { useVirtual, BETWEEN } = await load("thread/virtual", { "solid-js": `import { createEffect, createMemo, createSignal, flush, onCleanup } from ${J(SOLID)};` });
globalThis.CSS ??= { escape: (s) => s };
globalThis.requestAnimationFrame ??= (f) => setTimeout(f, 0);
globalThis.cancelAnimationFrame ??= (h) => clearTimeout(h);
const { firstInlineKey, inlinePendingFor, isInlineQueued, pendingFor, drawnAsSent, droppedHere, forget, idPart, blockedByAsk, takesNow, TURN_HANDOFF_MS, AHEAD_MS } = pending;
const { SELF_SENT } = await load("thread/systemMessage");
const { sysHeading } = await load("thread/systemSaid");
const { thread: WORDS } = await load("i18n/catalogs/en/thread");
const t = (key, params = {}) => WORDS[key.replace("thread.", "")].replace(/\{(\w+)\}/g, (_, name) => params[name]);
const { hubPlace } = order;
const { takeBackOf } = back;

const ME = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const PEER = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const GIVE_UP_MS = 120_000;
const settle = () => new Promise((r) => setTimeout(r, 0));

const byHub = { kind: "hub" };
const ROUTINE = { kind: "routine", routine: "rtn_1" };
const PAGE = { kind: "page", page: "spg_1", member: "mem_1" };
const SELF = { kind: "thread", thread: ME };
const OTHER = { kind: "thread", thread: PEER };
const MEMBER = { kind: "member", member: "mem_1" };
const THIRD = { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAX" };
/** What a queued row says of three messages of two agents, taken together (`batch`). */
const SEVERAL = { messages: 3, from: [PEER, THIRD.thread] };

const CHECK_IN = "What happened:\n- Check-in: place ready, unclaimed items in roles with free room (`at_once`); look over running work.";
const WAKE = "Your wake wak_01ARZ3NDEKTSV4RRFFQ69G5FAV fired: check CI";

const q = (id, text, by, at = Date.now(), more = {}) => ({ id, text, by, at, mentions: [], ...more });
const ag = (seq, at = Date.now()) => ({ kind: "ag", key: `t${seq}`, head: `t${seq}`, blocks: [], at, end: at, live: true, harness: null, model: null, how: null, error: null, ended: null });
const sysCopy = (seq, text, at = Date.now()) => ({ kind: "sys", key: `y${seq}`, summary: "Hive check-in", text, at, from: { kind: "system" } });
const agentCopy = (seq, text, sender = PEER, at = Date.now()) => ({ kind: "agent", key: `t${seq}`, senderThread: sender, text, at, from: { kind: "thread", thread: sender }, mentions: [] });
const meCopy = (seq, text, at = Date.now()) => ({ kind: "me", key: `m${seq}`, text, at, from: null, mentions: [] });
const strip = (queued) => queued.filter((m) => !isInlineQueued(m, ME));
const keys = (xs) => xs.map((x) => x.key);

test("classified as blocks.ts reads the copy: the hub's, a routine's, a view's, the hub's template naming the thread, another thread's", () => {
  const now = Date.now();
  let n = 0;
  // Each on a thread of its own: one that leaves a thread's queue while it waits is kept there (handed to its turn).
  // `self`: read on the thread itself (`ME`), whose id the hub's template names.
  const rows = (queued, self = false) => {
    const t = self ? ME : `t-classify-${++n}`;
    const out = inlinePendingFor(t, [], queued, "queued", now);
    forget(t);
    return out;
  };
  const [hub] = rows([q("h1", CHECK_IN, byHub, now)]);
  assert.deepEqual([hub.kind, hub.key, hub.summary, hub.text], ["sys", "qy-h1", "Hive check-in", CHECK_IN]);
  const [wake] = rows([q("h2", WAKE, byHub, now)]);
  assert.equal(wake.summary, "Scheduled wake fired");
  const [routine] = rows([q("r1", "Nightly digest: 3 items changed", ROUTINE, now)]);
  assert.deepEqual([routine.kind, routine.summary], ["sys", "Routine ran"]);
  const [page] = rows([q("p1", "Picked: option B", PAGE, now)]);
  assert.deepEqual([page.kind, page.summary], ["sys", "Sent via a view"]);
  const [self] = rows([q("s1", WAKE, SELF, now)], true);
  assert.deepEqual([self.kind, self.summary], ["sys", "Scheduled wake fired"], "a hub from before it said so names the thread itself");
  const tag = { kind: "role", role: "reviewer" };
  const [peer] = rows([q("o1", "Review is done: approve.", OTHER, now, { mentions: [tag] })]);
  assert.deepEqual([peer.kind, peer.key, peer.senderThread, peer.mentions], ["agent", "qt-o1", PEER, [tag]]);

  for (const by of [byHub, ROUTINE, PAGE, SELF, OTHER]) assert.equal(isInlineQueued(q("x", WAKE, by), ME), true, by.kind);
  // The thread's own, on words no template writes: what it sent itself (`thread_send`), never the member's. A queue
  // says who queued it, and a person on a line is `outside`, never the thread.
  assert.equal(isInlineQueued(q("x", "hey, are you around?", SELF), ME), true, "self, no template");
  assert.equal(isInlineQueued(q("x", WAKE, MEMBER), ME), false, "the member's");
  assert.equal(isInlineQueued(q("x", WAKE, { kind: "outside", name: "zap" }), ME), false, "an outside caller's");
  assert.equal(isInlineQueued(q("x", WAKE, undefined), ME), false, "no sender said");
  assert.equal(isInlineQueued(q("x", WAKE, { kind: "thread", thread: "" }), ME), false, "a thread with no id");
});

// #38572: what a thread queues for itself (`thread_send`, `thread_send_attached`, `thread_steer`, a `continue_with`) is
// drawn as its copy will be, a system row "Sent by this thread": never in the composer's Queued strip, nor its history.
test("a message a thread queued for itself is an inline system row, \"Sent by this thread\", never the strip's", () => {
  const now = Date.now();
  const said = "Stage batch 2/3: carry on with the next twelve files.";
  const att = { id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAV", name: "plan.md", mime: "text/markdown" };
  const mine = q("self-1", said, SELF, now, { attachments: [att] });
  const [row] = inlinePendingFor(ME, [], [mine], "queued", now);
  forget(ME);
  assert.deepEqual([row.kind, row.key, row.summary, row.text], ["sys", "qy-self-1", SELF_SENT, said]);
  assert.deepEqual(row.files, [att]);
  assert.equal(isInlineQueued(mine, ME), true);
  assert.equal(strip([mine]).length, 0, "no Queued strip");
  assert.deepEqual(takeBackOf(ME, [mine]).taken, [], "never taken back into the composer");
  // A hub template it carries still says what it is.
  assert.equal(inlinePendingFor("t-self-wake", [], [q("self-2", WAKE, { kind: "thread", thread: "t-self-wake" }, now)], "queued", now)[0].summary, "Scheduled wake fired");
  forget("t-self-wake");
  // The member's, a person on a line's, and one a channel brought in are not.
  assert.equal(isInlineQueued(q("x", said, MEMBER), ME), false, "the member's");
  assert.equal(isInlineQueued(q("x", said, { kind: "outside", name: "Ana" }), ME), false, "an outside caller's");
  assert.equal(isInlineQueued(q("x", said, SELF, now, { via: "imessage" }), ME), false, "a channel's");
  // Another thread's stays an agent's row.
  assert.equal(inlinePendingFor("t-self-peer", [], [q("o2", said, OTHER, now)], "queued", now)[0].kind, "agent");
  forget("t-self-peer");
});

// Step 3 M8: what a system row's words tagged comes with it, queued as in its copy; none tagged, none kept.
test("a queued system row keeps what its words tagged, and says nothing of tags it has none of", () => {
  const now = Date.now();
  const tags = [{ kind: "role", role: "rol_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, { kind: "model", model: "Opus 5.5", harness: "claude-code" }];
  const [tagged] = inlinePendingFor(ME, [], [q("self-t", "Batch 3/3 with the reviewer.", SELF, now, { mentions: tags })], "queued", now);
  forget(ME);
  assert.deepEqual([tagged.kind, tagged.summary, tagged.mentions], ["sys", SELF_SENT, tags]);
  const [hub] = inlinePendingFor("t-sys-tags", [], [q("h-t", CHECK_IN, byHub, now, { mentions: tags })], "queued", now);
  forget("t-sys-tags");
  assert.deepEqual(hub.mentions, tags, "the hub's too");
  for (const mentions of [[], undefined]) {
    const [bare] = inlinePendingFor("t-sys-bare", [], [q("s-b", "No tags here.", { kind: "thread", thread: "t-sys-bare" }, now, { mentions })], "queued", now);
    forget("t-sys-bare");
    assert.equal(bare.kind, "sys");
    assert.equal("mentions" in bare, false, J(mentions));
  }
});

test("Thread.tsx: a system row's body reads its words as a message's (Said, files last): a pill-attached block `send_attached` wrote is chips, never raw JSON", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const at = src.indexOf("function SystemMessage(");
  const sys = src.slice(at, src.indexOf("\n}\n", at));
  const body = sys.slice(sys.indexOf('<div class="sys-body" id={body()}>'), sys.indexOf("</div>", sys.indexOf('<div class="sys-body" id={body()}>')));
  assert.match(body, /<Said text=\{props\.turn\.text\} mentions=\{props\.turn\.mentions\} thread=\{props\.thread\} messageable=\{props\.messageable\} allowAttached=\{props\.turn\.attached === true\} allowDictated=\{false\} files=\{props\.turn\.files\} filesLast \/>/);
  assert.doesNotMatch(body, /<Paragraphs |<SentFiles /, "never the bare words and files, which draw a pill-attached block as its JSON");
  // Said draws the block as its chips, and under the words with filesLast.
  const said = src.slice(src.indexOf("function Said("), src.indexOf("\n}\n", src.indexOf("function Said(")));
  assert.match(said, /const attached = createMemo\(\(\) => \(props\.allowAttached !== false \? readAttached\(props\.text\) : null\)\);/);
  // A system row reads its block only where `thread.send_attached` wrote it (#44299 N6); anywhere else its words.
  assert.match(body, /allowAttached=\{props\.turn\.attached === true\}/, "SystemMessage reads a block send_attached wrote alone");
  assert.match(said, /<SentAttached attached=\{a\(\)\}/);
  // A channel's or a contact's thread reads the transcript keeping the words from before `via` on the member's side.
  // Read from the device's copy at once (no first-open flash), as `messageable` is.
  assert.match(src, /const legacyChannel = createMemo\(\(\) => isLegacyChannelThread\(row\(\) \?\? the\(\)\.row\("thread", props\.id\)\)\);/);
  assert.match(src, /read\(vs\.length \? pieces\.filter\(\(p\) => shows\(vs, n, p\.seq\)\) : pieces, props\.id, \{ legacyChannel: legacyChannel\(\) \}\)/);
  assert.match(src, /read\(currentPieces\(\), props\.id, \{ legacyChannel: legacyChannel\(\) \}\)/);
});

test("a message a channel brought in (`via`) is never drawn inline, whoever queued it", () => {
  for (const by of [byHub, ROUTINE, PAGE, SELF, OTHER]) {
    const m = q("v1", WAKE, by, Date.now(), { via: "imessage" });
    assert.equal(isInlineQueued(m, ME), false, by.kind);
    assert.deepEqual(inlinePendingFor("t-via", [], [m], "queued"), [], by.kind);
    assert.equal(strip([m]).length, 1, `${by.kind}: listed in the strip as it was`);
  }
  // An empty `via` is no channel.
  assert.equal(isInlineQueued(q("v2", WAKE, byHub, Date.now(), { via: "" }), ME), true);
  forget("t-via");
});

test("waiting for a slot: a system-only queue is drawn in the thread, and the composer lists nothing", () => {
  const t = "t-slot";
  const now = Date.now();
  const queued = [q("told:01XYZ", CHECK_IN, byHub, now), q("peer-1", "Here is the plan.", OTHER, now + 1)];
  const drawn = inlinePendingFor(t, [], queued, "queued", now + 2, true, 0);
  assert.deepEqual(keys(drawn), ["qy-told:01XYZ", "qt-peer-1"]);
  assert.equal(strip(queued).length, 0, "no Queued strip");
  // Never drawn as the member's bubble either.
  assert.deepEqual(pendingFor(t, [], queued, "queued", false, now + 2), []);
  // Drawn the same on every look while it waits.
  assert.deepEqual(keys(inlinePendingFor(t, [], queued, "queued", now + 5_000, true, 0)), ["qy-told:01XYZ", "qt-peer-1"]);
  forget(t);
});

test("files a queued message carries are drawn with it", () => {
  const att = { id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAV", name: "plan.pdf", mime: "application/pdf" };
  const [x] = inlinePendingFor("t-files", [], [q("f1", "See attached.", OTHER, Date.now(), { attachments: [att, att] })], "queued");
  assert.deepEqual(x.files, [{ id: att.id, name: "plan.pdf", mime: "application/pdf" }]);
  forget("t-files");
});

test("a mixed queue: the member's stay in the strip, moves are placed against the whole queue, take-back is the member's only", () => {
  const t = "t-mixed";
  const now = Date.now();
  const all = [q("m1", "first of mine", MEMBER, now), q("h1", CHECK_IN, byHub, now + 1), q("m2", "second of mine", MEMBER, now + 2), q("o1", "From a peer.", OTHER, now + 3)];
  assert.deepEqual(keys(inlinePendingFor(t, [], all, "queued", now + 4)), ["qy-h1", "qt-o1"]);
  const shown = strip(all).map((m) => m.id);
  assert.deepEqual(shown, ["m1", "m2"]);
  // m2 moved above m1 among the rows shown: placed before m1 in the whole queue, the hidden rows keeping theirs.
  assert.equal(hubPlace(all.map((m) => m.id), shown, "m2", 0), 0);
  // m1 moved below m2: after m2 in the whole queue with m1 taken out (h1, m2, o1).
  assert.equal(hubPlace(all.map((m) => m.id), shown, "m1", 1), 2);
  assert.deepEqual(takeBackOf(t, all).taken.map((m) => m.id), ["m1", "m2"]);
  forget(t);
});

test("its copy in ahead of the queue: drawn once, never beside it", () => {
  const t = "t-ahead";
  const now = Date.now();
  const queued = [q("h1", CHECK_IN, byHub, now)];
  assert.deepEqual(keys(inlinePendingFor(t, [ag(5, now - 10_000)], queued, "running", now)), ["qy-h1"]);
  // The copy lands while the queue still lists it.
  assert.deepEqual(inlinePendingFor(t, [ag(5, now - 10_000), sysCopy(6, CHECK_IN, now + 100)], queued, "running", now + 200), []);
  // Then the queue lets go of it: nothing kept for it.
  assert.deepEqual(inlinePendingFor(t, [ag(5, now - 10_000), sysCopy(6, CHECK_IN, now + 100)], [], "running", now + 400), []);
  // An older row of the same words is not its copy.
  const u = "t-ahead-old";
  assert.deepEqual(keys(inlinePendingFor(u, [sysCopy(2, CHECK_IN, now - 60_000)], queued, "running", now)), ["qy-h1"]);
  // A row of another kind in the same words is not its copy.
  assert.deepEqual(keys(inlinePendingFor(u, [meCopy(3, CHECK_IN, now + 100)], queued, "running", now + 200)), ["qy-h1"]);
  // Another thread's words from a third thread are not this peer's copy.
  const v = "t-ahead-agent";
  const peerQ = [q("o1", "Done.", OTHER, now)];
  assert.deepEqual(keys(inlinePendingFor(v, [agentCopy(4, "Done.", "thr_someone_else", now + 100)], peerQ, "running", now + 200)), ["qt-o1"]);
  assert.deepEqual(inlinePendingFor(v, [agentCopy(4, "Done.", PEER, now + 100)], peerQ, "running", now + 300), []);
  forget(t);
  forget(u);
  forget(v);
});

test("two identical queued messages: each copy is one of theirs, the oldest first", () => {
  const t = "t-twins";
  const now = Date.now();
  const queued = [q("h1", WAKE, byHub, now), q("h2", WAKE, byHub, now + 10)];
  assert.deepEqual(keys(inlinePendingFor(t, [], queued, "running", now + 20)), ["qy-h1", "qy-h2"]);
  // One copy in, both still queued: the second still drawn.
  assert.deepEqual(keys(inlinePendingFor(t, [sysCopy(6, WAKE, now + 100)], queued, "running", now + 200)), ["qy-h2"]);
  // The first leaves the queue: its copy is taken, the second still drawn.
  assert.deepEqual(keys(inlinePendingFor(t, [sysCopy(6, WAKE, now + 100)], [queued[1]], "running", now + 300)), ["qy-h2"]);
  // The second is handed to the turn: kept, its copy not in yet (the first's never taken for it).
  assert.deepEqual(keys(inlinePendingFor(t, [sysCopy(6, WAKE, now + 100)], [], "running", now + 400)), ["qy-h2"]);
  // Its own copy lands: gone.
  assert.deepEqual(inlinePendingFor(t, [sysCopy(6, WAKE, now + 100), sysCopy(7, WAKE, now + 500)], [], "running", now + 600), []);
  assert.deepEqual(inlinePendingFor(t, [sysCopy(6, WAKE, now + 100), sysCopy(7, WAKE, now + 500)], [], "running", now + 700), []);
  forget(t);
});

test("no blink from the queue to the transcript: kept under the same key while the turn starts, gone once its copy comes", () => {
  const t = "t-handoff";
  const now = Date.now();
  const turns = [ag(5, now - 30_000)];
  const queued = [q("h1", CHECK_IN, byHub, now)];
  assert.deepEqual(keys(inlinePendingFor(t, turns, queued, "queued", now)), ["qy-h1"]);
  // The slot opens: the turn takes it (still queued), then the queue lets go before the copy is written.
  inlinePendingFor(t, turns, queued, "running", now + 50, true, 0, "h1", true);
  for (const state of ["running", ""]) assert.deepEqual(keys(inlinePendingFor(t, turns, [], state, now + 100)), ["qy-h1"], state);
  // Its copy lands.
  const copied = [...turns, sysCopy(6, CHECK_IN, now + 200)];
  assert.deepEqual(inlinePendingFor(t, copied, [], "running", now + 300), []);
  assert.deepEqual(inlinePendingFor(t, copied, [], "running", now + 400), [], "never drawn again");
  // An agent's message the same way.
  const u = "t-handoff-agent";
  inlinePendingFor(u, turns, [q("o1", "Ready for review.", OTHER, now)], "queued", now);
  assert.deepEqual(keys(inlinePendingFor(u, turns, [], "running", now + 100)), ["qt-o1"]);
  assert.deepEqual(inlinePendingFor(u, [...turns, agentCopy(6, "Ready for review.", PEER, now + 200)], [], "running", now + 300), []);
  forget(t);
  forget(u);
});

test("handed while no turn starts or runs, ready: not kept; one taken back here is never kept", () => {
  const t = "t-handoff-idle";
  const now = Date.now();
  inlinePendingFor(t, [ag(5)], [q("h1", CHECK_IN, byHub, now)], "warm", now);
  assert.deepEqual(inlinePendingFor(t, [ag(5)], [], "warm", now + 100), []);
  const u = "t-handoff-dropped";
  inlinePendingFor(u, [ag(5)], [q("h-drop", CHECK_IN, byHub, now)], "running", now);
  droppedHere("h-drop");
  assert.deepEqual(inlinePendingFor(u, [ag(5)], [], "running", now + 100), []);
  forget(t);
  forget(u);
});

test("while the transcript is still being read: kept, matched to no copy, and marked only once it is read", () => {
  const t = "t-loading";
  const now = Date.now();
  inlinePendingFor(t, [], [q("h1", CHECK_IN, byHub, now)], "queued", now, false);
  // Out of the queue while the window still loads, the thread's state read as idle: kept all the same.
  assert.deepEqual(keys(inlinePendingFor(t, [], [], "warm", now + 100, false)), ["qy-h1"]);
  // A copy in an unread window is never matched.
  assert.deepEqual(keys(inlinePendingFor(t, [sysCopy(6, CHECK_IN, now + 50)], [], "running", now + 150, false)), ["qy-h1"]);
  // Read: the copy that was in before the mark is its copy all the same (written no earlier than it was queued).
  assert.deepEqual(inlinePendingFor(t, [ag(5, now - 1_000), sysCopy(6, CHECK_IN, now + 50)], [], "running", now + 200, true), []);
  // Read with no copy yet, a turn running: kept, then matched to the copy written after it.
  const u = "t-loading-later";
  inlinePendingFor(u, [], [q("h1", CHECK_IN, byHub, now)], "queued", now, false);
  inlinePendingFor(u, [], [], "running", now + 100, false);
  assert.deepEqual(keys(inlinePendingFor(u, [ag(5, now - 1_000)], [], "running", now + 200, true)), ["qy-h1"]);
  assert.deepEqual(inlinePendingFor(u, [ag(5, now - 1_000), sysCopy(7, CHECK_IN, now + 300)], [], "running", now + 400, true), []);
  forget(t);
  forget(u);
});

test("a kept row lets go once the thread settles, its copy is scrolled past, or it gives up; the drawing is woken for it", async () => {
  const now = Date.now();
  const hand = (t, p = pending) => {
    p.inlinePendingFor(t, [ag(5, now - 1_000)], [q("h1", CHECK_IN, byHub, now)], "queued", now);
    assert.deepEqual(keys(p.inlinePendingFor(t, [ag(5, now - 1_000)], [], "running", now + 100)), ["qy-h1"]);
  };
  hand("t-settles");
  assert.deepEqual(inlinePendingFor("t-settles", [ag(5, now - 1_000)], [], "warm", now + 200), [], "settled");
  hand("t-scrolled");
  assert.deepEqual(inlinePendingFor("t-scrolled", [ag(9, now - 1_000)], [], "running", now + 200, true, 8), [], "scrolled past");
  // A copy of its own (the module afresh, as N2): nothing woken yet, so the wake read below is the one the kept row
  // asked for, never an earlier one left from another test.
  const p = await load("thread/pending");
  assert.equal(p.wakeDue(), Infinity, "nothing asked yet");
  const before = Date.now();
  hand("t-gives-up", p);
  const after = Date.now();
  // Kept as it left the queue (`now + 100`): woken `GIVE_UP_MS` on, a hair after.
  const due = p.wakeDue();
  assert.ok(due >= before + GIVE_UP_MS + 10 && due <= after + GIVE_UP_MS + 10, `woken when it gives up: ${due - before} ms`);
  assert.deepEqual(keys(p.inlinePendingFor("t-gives-up", [ag(5, now - 1_000)], [], "running", now + GIVE_UP_MS)), ["qy-h1"]);
  assert.deepEqual(p.inlinePendingFor("t-gives-up", [ag(5, now - 1_000)], [], "running", now + GIVE_UP_MS + 200), [], "gave up");
  p.forget("t-gives-up");
  for (const t of ["t-settles", "t-scrolled"]) forget(t);
});

test("a thread no longer drawn forgets what it kept", () => {
  const t = "t-forget";
  const now = Date.now();
  inlinePendingFor(t, [ag(5)], [q("h1", CHECK_IN, byHub, now)], "queued", now);
  assert.deepEqual(keys(inlinePendingFor(t, [ag(5)], [], "running", now + 100)), ["qy-h1"]);
  forget(t);
  assert.deepEqual(inlinePendingFor(t, [ag(5)], [], "running", now + 200), []);
  forget(t);
});

test("never drawn as the member's bubble: the hub's, a routine's, a view's, another thread's, queued or handed", async () => {
  for (const by of [byHub, ROUTINE, PAGE, OTHER]) {
    const t = `t-not-mine-${by.kind}`;
    const now = Date.now();
    const m = q("x1", WAKE, by, now);
    assert.deepEqual(pendingFor(t, [ag(5)], [m], "queued", false, now), [], `${by.kind}: queued`);
    assert.deepEqual(pendingFor(t, [ag(5)], [], "running", false, now + 100), [], `${by.kind}: handed`);
    await settle();
    assert.deepEqual(pendingFor(t, [ag(5)], [m], "warm", true, now + 200), [], `${by.kind}: taken at once`);
    assert.equal(drawnAsSent([], m), false);
    await settle();
    forget(t);
  }
});

test("a quiet row's element id is safe, and no two keys read the same", () => {
  assert.equal(idPart("qy-told:01XYZ"), "qy-told_3a_01XYZ");
  assert.match(idPart(`${ME}`), /^[A-Za-z0-9_-]+$/);
  assert.notEqual(idPart("told:01XYZ"), idPart("told_3a_01XYZ"));
  assert.notEqual(idPart("a b"), idPart("a_20_b"));
  assert.equal(idPart("y12"), "y12");
});

// Review 1 (`#13397`) R1 to R4, and the Step 3 rulings on where rows go while a turn streams and how they come off the
// queue (P2-5, P2-6), the files they carry (M1) and which row a new thread opens (M4).

/** Every key once: a keyed list never holds two rows under one key. */
const once = (xs) => assert.equal(new Set(keys(xs)).size, xs.length, `keys once: ${keys(xs)}`);

test("R1: a kept row back in the queue under its own id is drawn once, from the queue", () => {
  const t = "t-r1";
  const now = Date.now();
  const h1 = q("told:01A", CHECK_IN, byHub, now);
  const turns = [ag(5, now - 1_000)];
  assert.deepEqual(keys(inlinePendingFor(t, turns, [h1], "queued", now)), ["qy-told:01A"]);
  // One pass reads the queue without it (the thread's row not read: no queue, a state of "").
  assert.deepEqual(keys(inlinePendingFor(t, turns, [], "", now + 50)), ["qy-told:01A"]);
  for (const at of [now + 100, now + 100_000]) {
    const back = inlinePendingFor(t, turns, [h1], "queued", at);
    once(back);
    assert.deepEqual(keys(back), ["qy-told:01A"]);
    assert.equal(back[0].qid, "told:01A", "the queue's row, which can be taken off it");
  }
  forget(t);
});

test("R2: only the head of the queue may have its copy in ahead of it, and only for a beat after the copy is seen", async () => {
  const t = "t-r2";
  const now = Date.now();
  const TEXT = "Check the inbox";
  // A copy of its own (the module afresh, as N2) for the whole play: nothing woken yet, so the wake read below is one this
  // test asked for, never one left from another test; and the reads after `forget` go through the `forget` they test.
  const p = await load("thread/pending");
  assert.equal(p.wakeDue(), Infinity, "nothing asked yet");
  const r1 = q("r1", TEXT, ROUTINE, now);
  const r2 = q("r2", TEXT, ROUTINE, now + 1_000);
  const turns = [ag(5, now - 5_000)];
  p.inlinePendingFor(t, turns, [r1, r2], "queued", now + 1_100);
  p.inlinePendingFor(t, turns, [r1, r2], "running", now + 60_000, true, 0, "r1", true);
  p.inlinePendingFor(t, turns, [r2], "running", now + 60_050, true, 0, null, true);
  const c1 = sysCopy(6, TEXT, now + 60_000);
  assert.deepEqual(keys(p.inlinePendingFor(t, [...turns, c1], [r2], "running", now + 60_100)), ["qy-r2"], "the copy is r1's");
  // Another thread and back: the copy is known still to be r1's, so r2 is never hidden behind it, not for a beat.
  p.forget(t);
  const open = now + 61_000;
  for (const ms of [0, 100, AHEAD_MS - 100, AHEAD_MS + 10]) assert.deepEqual(keys(p.inlinePendingFor(t, [...turns, c1], [r2], "running", open + ms)), ["qy-r2"], `switched back, at ${ms}`);
  p.forget(t);
  // A reload (the module afresh): which queued message the copy was taken for is not known any more, nor when the copy
  // was first seen.
  const r = await load("thread/pending");
  assert.equal(r.wakeDue(), Infinity, "nothing asked yet");
  const before = Date.now();
  assert.deepEqual(r.inlinePendingFor(t, [...turns, c1], [r2], "running", open), [], "the head, its copy just seen: a beat");
  const after = Date.now();
  const due = r.wakeDue();
  assert.deepEqual(keys(r.inlinePendingFor(t, [...turns, c1], [r2], "running", open + AHEAD_MS - 100)), [], "the beat runs from first sight");
  // The copy first seen at `open`: woken `AHEAD_MS` on, a hair after.
  assert.ok(due >= before + AHEAD_MS + 10 && due <= after + AHEAD_MS + 10, `woken when the beat ends: ${due - before} ms`);
  assert.deepEqual(keys(r.inlinePendingFor(t, [...turns, c1], [r2], "running", open + AHEAD_MS + 10)), ["qy-r2"], "then drawn: it still waits");
  r.forget(t);

  // A twin behind the head is never taken for the copy: the hub hands a turn only the head.
  const u = "t-r2-twin";
  const m1 = q("m1", "mine, first", MEMBER, now + 500);
  assert.deepEqual(keys(inlinePendingFor(u, [...turns, c1], [m1, r2], "running", open)), ["qy-r2"]);
  forget(u);

  // Nor while the transcript is still being read.
  const v = "t-r2-loading";
  assert.deepEqual(keys(inlinePendingFor(v, [...turns, c1], [r2], "running", open, false)), ["qy-r2"]);
  forget(v);
});

test("R3: a row taken off the queue while the thread waits for a slot goes at once; one taken by a turn is kept", () => {
  const t = "t-r3";
  const now = Date.now();
  const h1 = q("h1", CHECK_IN, byHub, now);
  const h2 = q("h2", WAKE, byHub, now + 1);
  const turns = [ag(5, now - 1_000)];
  inlinePendingFor(t, turns, [h1, h2], "queued", now + 2);
  // h1 cancelled elsewhere (another device, its sender, the record): never handed, as the record sets `running` first.
  assert.deepEqual(keys(inlinePendingFor(t, turns, [h2], "queued", now + 100)), ["qy-h2"]);
  assert.deepEqual(keys(inlinePendingFor(t, turns, [h2], "queued", now + 100_000)), ["qy-h2"]);
  // A row kept for a turn that then ended with no copy, the thread waiting again: let go of too.
  const u = "t-r3-kept";
  inlinePendingFor(u, turns, [h1], "queued", now);
  assert.deepEqual(keys(inlinePendingFor(u, turns, [], "running", now + 100)), ["qy-h1"]);
  assert.deepEqual(inlinePendingFor(u, turns, [], "queued", now + 200), []);
  forget(t);
  forget(u);
});

test("a row put back that the transcript shows already (in_transcript) is that row alone: waiting, taken again, and after", () => {
  const SETUP = "Project setup started for Books.\n\nThis discussion is where the member sets it up with you.";
  for (const [by, copy] of [[byHub, sysCopy], [OTHER, (seq, text, at) => agentCopy(seq, text, PEER, at)]]) {
    const now = Date.now();
    const shown = [ag(5, now - 1_000), copy(6, SETUP, now)];
    const back = q("failed-01S", SETUP, by, now + 300, { in_transcript: true });
    const t = `t-shown-inline-${by.kind}`;
    for (const [state, taking] of [["warm", null], ["queued", null], ["running", "failed-01S"]])
      assert.deepEqual(keys(inlinePendingFor(t, shown, [back], state, now + 60_000, true, 0, taking)), [], `${by.kind}, ${state}`);
    assert.equal(isInlineQueued(back, ME), true, "nor the composer's to list");
    // A turn took it: kept for no copy, as none comes.
    assert.deepEqual(keys(inlinePendingFor(t, shown, [], "running", now + 61_000)), [], `${by.kind}: no ghost`);
    forget(t);
    // Never shown (its node never had it): drawn while it waits, as before.
    const u = `t-unshown-inline-${by.kind}`;
    const { in_transcript: _, ...unshown } = back;
    assert.equal(inlinePendingFor(u, [ag(5, now - 1_000)], [unshown], "queued", now + 400).length, 1, `${by.kind}: never shown`);
    forget(u);
  }
});

test("R4: a message the hub puts back (failed-, folded-) lets go of the row its turn took, over passes or in one", () => {
  for (const prefix of ["failed-", "folded-"]) {
    for (const state of ["queued", "running", "warm"]) {
      const now = Date.now();
      const h1 = q("told:01B", CHECK_IN, byHub, now);
      const back = q(`${prefix}01B`, CHECK_IN, byHub, now + 300);
      const turns = [ag(5, now - 1_000)];
      // Over passes: taken, out of the queue (kept), then put back.
      const t = `t-r4-${prefix}${state}`;
      inlinePendingFor(t, turns, [h1], "queued", now);
      inlinePendingFor(t, turns, [h1], "running", now + 100, true, 0, "told:01B", true);
      assert.deepEqual(keys(inlinePendingFor(t, turns, [], "running", now + 200)), ["qy-told:01B"]);
      const after = inlinePendingFor(t, turns, [back], state, now + 400);
      assert.deepEqual(keys(after), [`qy-${prefix}01B`], `${prefix} ${state}`);
      assert.deepEqual(keys(inlinePendingFor(t, turns, [back], state, now + 500)), [`qy-${prefix}01B`], `${prefix} ${state}: stays once`);
      // In one pass: the original leaves the queue as the put-back comes.
      const u = `t-r4-same-${prefix}${state}`;
      inlinePendingFor(u, turns, [h1], "queued", now);
      inlinePendingFor(u, turns, [h1], "running", now + 100, true, 0, "told:01B", true);
      assert.deepEqual(keys(inlinePendingFor(u, turns, [back], state, now + 200)), [`qy-${prefix}01B`], `${prefix} ${state}: one pass`);
      forget(t);
      forget(u);
    }
  }
  // A put-back of other words lets go of nothing; one lets go of one kept row at most, the oldest first.
  const now = Date.now();
  const turns = [ag(5, now - 1_000)];
  const v = "t-r4-other";
  inlinePendingFor(v, turns, [q("h1", CHECK_IN, byHub, now)], "queued", now);
  inlinePendingFor(v, turns, [], "running", now + 100);
  assert.deepEqual(keys(inlinePendingFor(v, turns, [q("failed-09", WAKE, byHub, now + 200)], "running", now + 300)), ["qy-h1", "qy-failed-09"]);
  const w = "t-r4-two";
  inlinePendingFor(w, turns, [q("a1", WAKE, byHub, now), q("a2", WAKE, byHub, now + 1)], "queued", now + 2);
  inlinePendingFor(w, turns, [], "running", now + 100);
  assert.deepEqual(keys(inlinePendingFor(w, turns, [q("failed-a1", WAKE, byHub, now + 200)], "running", now + 300)), ["qy-a2", "qy-failed-a1"]);
  forget(v);
  forget(w);
});

test("P2-5: while a turn streams, what waits for a later turn is drawn after it; the row it took, and kept rows, before", () => {
  const t = "t-next";
  const now = Date.now();
  const turns = [ag(5, now - 1_000)];
  const queued = [q("h1", CHECK_IN, byHub, now), q("o1", "Here is the plan.", OTHER, now + 1), q("m1", "mine", MEMBER, now + 2), q("r1", "Digest", ROUTINE, now + 3)];
  const split = (xs) => [keys(xs.filter((x) => !x.nextTurn)), keys(xs.filter((x) => x.nextTurn))];
  // Its own turn streams, having taken h1 (still queued while the node takes it).
  assert.deepEqual(split(inlinePendingFor(t, turns, queued, "running", now + 10, true, 0, "h1", true)), [["qy-h1"], ["qt-o1", "qy-r1"]]);
  // The node has it: out of the queue, kept until its copy comes, still before the live end.
  const rest = queued.slice(1);
  assert.deepEqual(split(inlinePendingFor(t, turns, rest, "running", now + 20, true, 0, null, true)), [["qy-h1"], ["qt-o1", "qy-r1"]]);
  // No turn streams (the thread waits for a slot, or is idle or parked): all of them before the slot's wait.
  const u = "t-next-idle";
  for (const state of ["queued", "warm", "parked"]) assert.deepEqual(split(inlinePendingFor(u, turns, rest, state, now + 30)), [["qt-o1", "qy-r1"], []], state);
  // A turn run ahead while the thread waits (`liveTurn`, no `taking`): every queued row is for a later turn.
  assert.deepEqual(split(inlinePendingFor(u, turns, rest, "queued", now + 40, true, 0, null, true)), [[], ["qt-o1", "qy-r1"]]);
  forget(t);
  forget(u);
});

test("P2-6: a row still queued and not taken can be taken off the queue here; one a turn took cannot", () => {
  const t = "t-qid";
  const now = Date.now();
  const turns = [ag(5, now - 1_000)];
  const queued = [q("h1", CHECK_IN, byHub, now), q("o1", "Ready.", OTHER, now + 1)];
  const qids = (xs) => xs.map((x) => [x.key, x.qid ?? null]);
  assert.deepEqual(qids(inlinePendingFor(t, turns, queued, "queued", now + 10)), [["qy-h1", "h1"], ["qt-o1", "o1"]], "waiting for a slot");
  assert.deepEqual(qids(inlinePendingFor(t, turns, queued, "running", now + 20, true, 0, "h1", true)), [["qy-h1", null], ["qt-o1", "o1"]], "taking");
  assert.deepEqual(qids(inlinePendingFor(t, turns, [queued[1]], "running", now + 30, true, 0, null, true)), [["qy-h1", null], ["qt-o1", "o1"]], "kept");
  // Taken off here: gone at once, never kept as if handed.
  droppedHere("o1");
  assert.deepEqual(qids(inlinePendingFor(t, turns, [], "running", now + 40, true, 0, null, true)), [["qy-h1", null]]);
  forget(t);
});

test("N2: a turn that ends with more queued keeps them for the next one through the handoff, never bounced into the flow", () => {
  assert.equal(TURN_HANDOFF_MS, AHEAD_MS, "as long as a copy may be a beat ahead");
  const now = Date.now();
  const turns = [ag(5, now - 1_000)];
  const o1 = q("o1", "Ready.", OTHER, now);
  const r1 = q("r1", "Digest", ROUTINE, now + 1);
  const split = (xs) => [keys(xs.filter((x) => !x.nextTurn)), keys(xs.filter((x) => x.nextTurn))];

  // (a) running -> warm (end_turn) -> running (want_turn, taking o1): r1 never leaves the foot, o1 only once taken.
  const t = "t-handoff";
  assert.deepEqual(split(inlinePendingFor(t, turns, [o1, r1], "running", now + 10, true, 0, null, true)), [[], ["qt-o1", "qy-r1"]], "streaming");
  assert.deepEqual(split(inlinePendingFor(t, turns, [o1, r1], "warm", now + 20, true, 0, null, false)), [[], ["qt-o1", "qy-r1"]], "the beat between turns");
  assert.deepEqual(split(inlinePendingFor(t, turns, [o1, r1], "warm", now + 20 + TURN_HANDOFF_MS - 10, true, 0, null, false)), [[], ["qt-o1", "qy-r1"]], "still within it");
  assert.deepEqual(split(inlinePendingFor(t, turns, [o1, r1], "running", now + 20 + TURN_HANDOFF_MS - 5, true, 0, "o1", true)), [["qt-o1"], ["qy-r1"]], "the next turn takes the head");
  forget(t);

  // (b) no next turn within TURN_HANDOFF_MS: the rows settle back into the flow, and stay there.
  const u = "t-handoff-expires";
  inlinePendingFor(u, turns, [o1, r1], "running", now + 10, true, 0, null, true);
  assert.deepEqual(split(inlinePendingFor(u, turns, [o1, r1], "warm", now + 20)), [[], ["qt-o1", "qy-r1"]]);
  assert.deepEqual(split(inlinePendingFor(u, turns, [o1, r1], "warm", now + 20 + TURN_HANDOFF_MS + 1)), [["qt-o1", "qy-r1"], []], "expired");
  assert.deepEqual(split(inlinePendingFor(u, turns, [o1, r1], "warm", now + 20 + TURN_HANDOFF_MS + 500)), [["qt-o1", "qy-r1"], []], "never armed again");
  forget(u);

  // (c) no next turn is coming: let go of at once.
  for (const state of ["queued", "archived", "parked", "failed", "asleep", ""]) {
    const v = `t-handoff-${state || "unread"}`;
    inlinePendingFor(v, turns, [o1, r1], "running", now + 10, true, 0, null, true);
    assert.deepEqual(split(inlinePendingFor(v, turns, [o1, r1], state, now + 20)), [["qt-o1", "qy-r1"], []], state || "unread");
    forget(v);
  }
  // An open ask of its own blocks it: at once, and not again once it is answered within the beat.
  const b = "t-handoff-blocked";
  inlinePendingFor(b, turns, [o1, r1], "running", now + 10, true, 0, null, true);
  assert.deepEqual(split(inlinePendingFor(b, turns, [o1, r1], "warm", now + 20, true, 0, null, false, true)), [["qt-o1", "qy-r1"], []], "blocked");
  assert.deepEqual(split(inlinePendingFor(b, turns, [o1, r1], "warm", now + 30, true, 0, null, false, false)), [["qt-o1", "qy-r1"], []], "answered: no turn ended since");
  forget(b);
  // The queue emptied: nothing held over (and nothing armed for a queue that fills again later).
  const e = "t-handoff-empty";
  inlinePendingFor(e, turns, [o1], "running", now + 10, true, 0, null, true);
  assert.deepEqual(inlinePendingFor(e, turns, [], "warm", now + 20), []);
  assert.deepEqual(split(inlinePendingFor(e, turns, [r1], "warm", now + 30)), [["qy-r1"], []], "filled again: in the flow");
  forget(e);
  // A thread drawn again (`forget`) starts with no handoff: the turn that ended is not known here.
  const f = "t-handoff-forgot";
  inlinePendingFor(f, turns, [o1, r1], "running", now + 10, true, 0, null, true);
  forget(f);
  assert.deepEqual(split(inlinePendingFor(f, turns, [o1, r1], "warm", now + 20)), [["qt-o1", "qy-r1"], []]);
  forget(f);
});

test("N2: the handoff itself wakes the drawing when it ends, not an earlier wake left from elsewhere", async () => {
  // A copy of its own (the module afresh): nothing woken yet, so the wake read below is the one the handoff asked for.
  const p = await load("thread/pending");
  assert.equal(p.wakeDue(), Infinity, "nothing asked yet");
  const now = Date.now();
  const turns = [ag(5, now - 1_000)];
  const queued = [q("o1", "Ready.", OTHER, now), q("r1", "Digest", ROUTINE, now + 1)];
  const t = "t-handoff-wake";
  p.inlinePendingFor(t, turns, queued, "running", now + 10, true, 0, null, true);
  assert.equal(p.wakeDue(), Infinity, "a live turn arms no handoff");
  const before = Date.now();
  assert.equal(p.inlinePendingFor(t, turns, queued, "warm", now + 20, true, 0, null, false).filter((x) => x.nextTurn).length, 2, "handed off");
  const after = Date.now();
  // `handedOff` asks for `until - now + 10` from now: the handoff's end, a hair after.
  const due = p.wakeDue();
  assert.ok(due >= before + p.TURN_HANDOFF_MS + 10 && due <= after + p.TURN_HANDOFF_MS + 10, `woken when the handoff ends: ${due - before} ms`);
  p.forget(t);
});

test("N2: blocked reads an open blocking ask of the thread's own, as takesNow does", () => {
  const asks = [{ thread: ME, blocking: false }, { thread: PEER, blocking: true }];
  assert.equal(blockedByAsk(ME, asks), false);
  assert.equal(blockedByAsk(PEER, asks), true);
  assert.equal(takesNow("warm", PEER, asks), false);
  assert.equal(takesNow("warm", ME, asks), true);
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const memo = src.slice(src.indexOf("const inlineQueued = createMemo("), src.indexOf("const inlineCurrent = "));
  assert.match(memo, /const blocked = blockedByAsk\(props\.id, \[\.\.\.m\.asks\(\), \.\.\.m\.asksAway\(\)\.settled\]\);/);
  assert.match(memo, /inlinePendingFor\(props\.id, turns\(\), [^\n]*, taking, liveTurn, blocked, turnSince\(row\(\)\), turnUnsaid\(row\(\)\)\)/);
});

test("Thread.tsx: SystemMessage ends on its chevron in AgentMessage's slot, after Remove, never inside the fold", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const fn = (name) => {
    const at = src.indexOf(`function ${name}(`);
    return src.slice(at, src.indexOf("\n}\n", at));
  };
  const slot = /<RemoveQueued onRemove=\{props\.onRemove\}(?: all=\{batch\(\)\?\.messages\})? \/>\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<Show when=\{opens\(\)\}>\s*<span class="act-c sys-chv" aria-hidden="true" onClick=\{\(\) => props\.onToggle\(\)\}>\s*<Ic i="i-chev" class="ic s chv" \/>\s*<\/span>\s*<\/Show>\s*<\/div>/;
  for (const name of ["SystemMessage", "AgentMessage"]) {
    const body = fn(name);
    assert.match(body, slot, `${name}: Remove, then the chevron, last in the row`);
    const fold = body.slice(body.indexOf('<button type="button" class="fold sys-btn"'), body.indexOf("</button>", body.indexOf('<button type="button" class="fold sys-btn"')));
    assert.doesNotMatch(fold, /i-chev/, `${name}: no chevron inside the fold`);
  }
});

test("M1: a file a queued message lists is drawn only with an attachment's id, as its copy's are", () => {
  const good = { id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAV", name: "plan.pdf", mime: "application/pdf" };
  const bad = [{ id: "att_short", name: "x.txt" }, { id: "file_01ARZ3NDEKTSV4RRFFQ69G5FAV", name: "y.txt" }, { id: "att_01ARZ3NDEKTSV4RRFFQ69G5FAI", name: "z.txt" }];
  const [x] = inlinePendingFor("t-m1", [], [q("f1", "See attached.", OTHER, Date.now(), { attachments: [...bad, good] })], "queued");
  assert.deepEqual(x.files, [{ id: good.id, name: "plan.pdf", mime: "application/pdf" }]);
  const [y] = inlinePendingFor("t-m1-none", [], [q("f2", "Nothing real.", OTHER, Date.now(), { attachments: bad })], "queued");
  assert.equal(y.files, undefined);
  forget("t-m1");
  forget("t-m1-none");
});

test("M4: a new thread opens its first inline row only when it is the head of the queue, or a turn took it", () => {
  const t = "t-m4";
  const now = Date.now();
  const h1 = q("h1", CHECK_IN, byHub, now);
  const m1 = q("m1", "mine, first", MEMBER, now - 10);
  const first = (queued, ahead = 0) => firstInlineKey(inlinePendingFor(t, [], queued, "queued", now).filter((x) => !x.nextTurn), queued, ME, ahead);
  assert.equal(first([h1]), "qy-h1");
  assert.equal(first([m1, h1]), null, "the member's waits ahead of it");
  assert.equal(first([h1], 1), null, "the member's is drawn as sent ahead of it");
  assert.equal(first([]), null);
  forget(t);
  // Taken by a turn (no longer queued) with the member's queued after it: it is the first all the same.
  const u = "t-m4-kept";
  inlinePendingFor(u, [], [h1], "queued", now);
  const kept = inlinePendingFor(u, [], [m1], "running", now + 100);
  assert.equal(firstInlineKey(kept, [m1], ME), "qy-h1");
  forget(u);
});

test("never two rows under one key, whatever the queue says", () => {
  const t = "t-once";
  const now = Date.now();
  const h1 = q("h1", WAKE, byHub, now);
  const turns = [ag(5, now - 1_000)];
  inlinePendingFor(t, turns, [h1], "queued", now);
  inlinePendingFor(t, turns, [], "running", now + 100);
  // The queue lists one id twice (a duplicate row from an older hub): drawn once.
  const xs = inlinePendingFor(t, turns, [h1, h1], "running", now + 200);
  once(xs);
  assert.deepEqual(keys(xs), ["qy-h1"]);
  forget(t);
});

test("the phone keeps an agent's tag whole or ellipsized, never cut mid-glyph", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const css = readFileSync(resolve(here, "../src/design/thread-unified.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const rule = (sel) => {
    const at = css.indexOf(sel + "{");
    assert.ok(at >= 0, `no rule for ${sel}`);
    return css.slice(at + sel.length + 1, css.indexOf("}", at));
  };
  // text-overflow does nothing on app.css's inline-flex chip: the tag is a block with the chip's 20px line.
  const tag = rule(".th .sys-ag .sys-tag");
  for (const d of ["display:inline-block", "line-height:20px", "overflow:hidden", "text-overflow:ellipsis"]) assert.ok(tag.includes(d), d);
  assert.match(rule(":is(.phn,.phw) .th .sys-h"), /gap:2px/);
  const folded = ":is(.phn,.phw) .th .sys-ag:not([data-open])";
  assert.match(rule(`${folded} .sys-btn`), /grid-template-columns:auto fit-content\(62%\) minmax\(0,1fr\) auto/);
  // No 25% of an already narrow grid track (the folded tag drawn as one letter).
  assert.match(rule(`${folded} .sys-tag`), /max-width:100%/);
  const open = ":is(.phn,.phw) .th .sys-ag[data-open]";
  assert.match(rule(`${open} .sys-who`), /max-width:62%/);
  const openTag = rule(`${open} .sys-tag`);
  for (const d of ["flex:0 1 auto", "min-width:0", "max-width:45%"]) assert.ok(openTag.includes(d), d);
});

test("a hub's or agent's line ends where an activity line does: its time 8px from a flush 14px chevron", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const css = readFileSync(resolve(here, "../src/design/thread-unified.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  // The rule whose selector is exactly `sel` (at a line's start or after a `}`), never one that ends with it.
  const at = (sel) => {
    const m = new RegExp(`(^|\\})${sel.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\{`, "m").exec(css);
    assert.ok(m, `no rule for ${sel}`);
    return m.index + m[1].length;
  };
  const rule = (sel) => {
    const i = at(sel) + sel.length + 1;
    return css.slice(i, css.indexOf("}", i));
  };
  // `.act-b` (BackgroundLine, DiscussionLine): 8px between its parts, its chevron a bare 14px glyph at the end.
  assert.match(rule(".th .act-b"), /gap:8px/);
  assert.match(rule(".th .sys-h"), /^gap:8px$/);
  const chv = rule(".th .sys-chv");
  assert.match(chv, /width:14px/, "the chevron's slot is its glyph's width, never wider (a 24px slot inset it 5px)");
  assert.doesNotMatch(chv, /width:24px/);
  for (const d of ["display:inline-grid", "place-items:center", "height:32px"]) assert.ok(chv.includes(d), d);
  // The phone's 2px between its 44px buttons stays, and comes after the 8px so it wins there.
  assert.match(rule(":is(.phn,.phw) .th .sys-h"), /gap:2px/);
  assert.ok(at(".th .sys-h") < at(":is(.phn,.phw) .th .sys-h"), "the phone's 2px is laid after the 8px");
  // On the phone the chevron keeps 8px before it (2px and 6px) whatever comes before it: the time, or a 44px Open or
  // Remove (a press for the fold never lands on them). Never only after the fold (`.sys-btn+.sys-chv`).
  assert.match(rule(":is(.phn,.phw) .th .sys-chv"), /^margin-inline-start:6px$/);
  assert.doesNotMatch(css, /\.sys-btn\+\.sys-chv/);
  // Its 44px under a finger stays.
  assert.match(css, /:is\(\.phn,\.phw\) \.th \.act-b,:is\(\.phn,\.phw\) \.th \.sys-chv\{min-height:44px\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\.th \.act-b,\.th \.sys-chv\{min-height:44px\}\}/);
});

// The long thread's list (thread/virtual.ts) measures every direct child of the scroller marked `data-k` as one of its
// turns. The queued rows drawn in the flow (`inlineCurrent`) are direct children too, after the list's bottom spacer
// (`.vsp`), so `.th .msgs>.sys` and `.act+.act` still style them: they carry their key as `data-q`, never `data-k`, and
// the list never takes one for a turn of its own. Those for a later turn (`inlineNext`) are drawn in the thread's foot
// instead (`.th-foot`, QueuedNext.tsx), where `.th-qnext-l>.act+.act` resets the flow's step back.

/** Turns of mixed heights, as a long thread has them (virtual.test.mjs). */
const mixedTurns = (n) => {
  const hs = [60, 900, 60, 420, 60, 700, 120, 900, 60, 260];
  return Array.from({ length: n }, (_, i) => ({ k: `t${i}`, h: hs[i % hs.length] }));
};
const vTick = () => new Promise((r) => setTimeout(r, 0));
async function vSettle(n = 12) {
  for (let i = 0; i < n; i++) {
    solid.flush();
    await vTick();
  }
}

/**
 * The scroller as the browser lays it out: the spacer above, the turns the list draws, the spacer below, then the
 * queued rows inline (`tail`, each a height), marked by `mark` (`q`, as Thread.tsx draws them). Selectors are read as
 * the browser reads them: `[data-k]` finds only what carries `data-k`.
 */
function laidPane(turns, tail, mark, { height = 800, width = 800 } = {}) {
  let top = 0;
  const el = { clientHeight: height, clientWidth: width, list: null };
  const laid = () => {
    const s = el.list.span();
    const nodes = [];
    let y = s.start > 0 ? Math.max(0, s.above - BETWEEN) + BETWEEN : 0;
    for (let i = s.start; i < s.end; i++) {
      nodes.push({ dataset: { k: turns[i].k }, offsetTop: y, offsetHeight: turns[i].h - BETWEEN });
      y += turns[i].h;
    }
    y += s.below > 0 ? Math.max(0, s.below - BETWEEN) + BETWEEN : 0;
    tail.forEach((h, i) => {
      nodes.push({ dataset: { [mark]: `qy-h${i}` }, offsetTop: y, offsetHeight: h - BETWEEN, tail: true });
      y += h;
    });
    return { nodes, height: y };
  };
  const attrOf = (sel) => /\[data-([a-z]+)/.exec(sel)?.[1];
  Object.defineProperty(el, "scrollHeight", { get: () => laid().height });
  const clamp = (v) => Math.max(0, Math.min(v, el.scrollHeight - el.clientHeight));
  Object.defineProperty(el, "scrollTop", { get: () => (top = clamp(top)), set: (v) => (top = clamp(v)) });
  el.scrollBy = (d) => (top = clamp(top + d));
  el.querySelectorAll = (sel) => laid().nodes.filter((n) => n.dataset[attrOf(sel)] !== undefined);
  el.querySelector = (sel) => {
    const a = attrOf(sel);
    const v = /="([^"]*)"/.exec(sel)?.[1];
    return laid().nodes.find((n) => n.dataset[a] !== undefined && (v === undefined || n.dataset[a] === v)) ?? null;
  };
  el.turnOnScreen = () => laid().nodes.some((n) => !n.tail && n.offsetTop < top + el.clientHeight && n.offsetTop + n.offsetHeight > top);
  el.tailOnScreen = () => laid().nodes.some((n) => n.tail && n.offsetTop < top + el.clientHeight);
  return el;
}

/** 240 turns held at the end with `tail` after them: scrolled up 12,000px, then back down to the end. */
async function upAndBack(tail, mark) {
  const turns = mixedTurns(240);
  const el = laidPane(turns, tail, mark);
  const [items] = solid.createSignal(
    turns.map((t) => ({ k: t.k })),
    { ownedWrite: true },
  );
  let atEnd = true;
  let v;
  const dispose = solid.createRoot((d) => {
    v = useVirtual({ items, key: (t) => t.k, scroller: () => el, atEnd: () => atEnd, follow: () => atEnd });
    return d;
  });
  el.list = v;
  await vSettle();
  for (let i = 0; i < 6; i++) {
    el.scrollTop = el.scrollHeight;
    v.scrolled();
    await vSettle();
  }
  atEnd = false;
  v.scrolled();
  await vSettle();
  const trueBelow = () => turns.slice(v.span().end).reduce((a, t) => a + t.h, 0);
  const drift = [];
  for (let i = 0; i < 30; i++) {
    el.scrollBy(-400);
    v.scrolled();
    await vSettle();
    drift.push(Math.round(v.span().below) - trueBelow());
  }
  let blank = 0;
  let steps = 0;
  for (; steps < 2000 && el.scrollTop < el.scrollHeight - el.clientHeight - 1; steps++) {
    el.scrollBy(400);
    v.scrolled();
    await vSettle(4);
    if (!el.turnOnScreen() && !el.tailOnScreen()) blank++;
  }
  const end = { atBottom: el.scrollTop >= el.scrollHeight - el.clientHeight - 1, tail: el.tailOnScreen(), last: v.span().end === turns.length };
  dispose();
  return { drift, blank, steps, end };
}

test("a queued row inline after the list (data-q, no data-k) is never measured as a turn: up 12,000px and back, nothing blank", async () => {
  const { drift, blank, steps, end } = await upAndBack([56], "q");
  // Every step up, what the list holds below what it draws is what the turns there really take.
  assert.deepEqual(
    drift.filter((d) => Math.abs(d) > 1),
    [],
    `below drifted from the turns under it: ${J(drift)}`,
  );
  // Back down: every screen shows a turn or the queued row, and the end is reached with the last turn drawn.
  assert.equal(blank, 0, `${blank} blank screens of ${steps}`);
  assert.deepEqual(end, { atBottom: true, tail: true, last: true });
});

test("Thread.tsx: the quiet rows mark a queued one data-q (never data-k), toggled by it, Remove only with a composer", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const fn = (name) => {
    const at = src.indexOf(`function ${name}(`);
    assert.ok(at >= 0, `no ${name}`);
    return src.slice(at, src.indexOf("\n}\n", at));
  };
  const marks = 'data-k={props.queued ? undefined : props.turn.key} data-q={props.queued ? props.turn.key : undefined}';
  for (const name of ["SystemMessage", "AgentMessage"]) {
    const body = fn(name);
    assert.match(body, /queued\?: boolean/, `${name} takes queued`);
    const root = body.slice(body.indexOf("return ("), body.indexOf(">", body.indexOf("<div", body.indexOf("return ("))));
    assert.ok(root.includes(marks), `${name}'s row: ${root}`);
    assert.doesNotMatch(body, /data-k=\{props\.turn\.key\}/, `${name} never marks a row data-k unconditionally`);
  }
  assert.match(src, /const toggleSys = \(key: string, attr = "data-k"\) => \{\s*(?:\/\/[^\n]*\s*)*keepRowInPlace\(key, attr\);/);
  const at = src.indexOf("const inlineRow = ");
  assert.ok(at >= 0, "no inlineRow");
  const row = src.slice(at, src.indexOf("\n  };\n", at));
  assert.match(row, /return qid && !settled\(\) && messageable\(\) \? \(\) => removeQueued\(qid\) : undefined;/);
  for (const name of ["AgentMessage", "SystemMessage"]) {
    const tag = row.slice(row.indexOf(`<${name} `), row.indexOf("/>", row.indexOf(`<${name} `)));
    assert.ok(tag.includes('onToggle={() => toggleSys(t().key, "data-q")}'), `${name}: ${tag}`);
    assert.match(tag, /\squeued(\s|$)/, `${name} is drawn queued`);
  }
});

// What waits for the next turn while one streams (`inlineNext`) is drawn in the thread's foot (QueuedNext.tsx),
// directly above the background group and under its one hairline, never in the scrolling flow: folded to one
// disclosure line ("Queued N", the twin of the group's own), its rows still `data-q` (never `data-k`, which the list
// would measure as a turn). A row still in the queue (`qid`) is marked `data-q-wait` and said "Queued …"; one a
// running turn already took (no `qid`) is drawn as its transcript copy will be.

test("Thread.tsx: rows for the next turn sit in the foot above the background group, never in the flow, never data-k", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const live = src.indexOf("<Live turn={liveAg()}");
  const current = src.indexOf("<For each={inlineCurrent()}");
  assert.ok(live >= 0 && current >= 0 && current < live, "inlineCurrent above the live line");
  assert.doesNotMatch(src, /<For each=\{inlineNext\(\)\}/, "inlineNext is never drawn in the flow");
  assert.doesNotMatch(src, /class="th-qnext/, "the Queued section is QueuedNext's alone");
  assert.match(src, /import \{ QueuedNext \} from "\.\/QueuedNext";/);
  // In the foot, directly before the background group: one mount, the rows drawn as the flow draws a queued one.
  const foot = src.slice(src.indexOf('<div class="th-foot">'), src.indexOf("</div>", src.indexOf('<div class="th-foot">')));
  assert.match(foot, /^<div class="th-foot">\s*<QueuedNext thread=\{props\.id\} items=\{inlineNext\(\)\} row=\{inlineRow\} onGone=\{focusComposer\} room=\{footRoom\} field=\{composerField\} \/>\s*<Tray /);
  assert.equal(src.split("<QueuedNext ").length, 2, "QueuedNext drawn once");
  assert.equal(src.split('<div class="th-foot">').length, 2, "one foot");
  // The rows say whether they still wait: by their queue id, so a row a turn took is never marked.
  const ir = src.slice(src.indexOf("const inlineRow = "), src.indexOf("\n  };\n", src.indexOf("const inlineRow = ")));
  for (const name of ["AgentMessage", "SystemMessage"]) {
    const tag = ir.slice(ir.indexOf(`<${name} `), ir.indexOf("/>", ir.indexOf(`<${name} `)));
    assert.ok(tag.includes("waiting={!!t().qid}"), `${name}: ${tag}`);
  }
});

test("QueuedNext.tsx: folded by default to one disclosure line with its count, reset per thread and once emptied", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/QueuedNext.tsx"), "utf8");
  const code = src.replace(/^\s*\/\/[^\n]*$/gm, "");
  const room = readFileSync(resolve(here, "../src/thread/footRoom.ts"), "utf8");
  assert.match(room, /const \[left, setLeft\] = createSignal<readonly FootLine\[\]>\(\[\], \{ ownedWrite: true \}\);/, "starts folded");
  assert.match(code, /const open = \(\) => !sheet\(\) && props\.room\.drawn\("queued"\);/);
  // Folded again on another thread, and once the queue for the next turn empties.
  assert.match(code, /createEffect\(\s*\(\) => props\.thread,\s*\(_, was\) => \{\s*if \(was === undefined\) return;\s*fold\(\);\s*setSheet\(false\);\s*\},\s*\);/);
  assert.match(code, /createEffect\(\s*\(\) => props\.items\.length === 0,\s*\(empty\) => void \(empty && fold\(\)\),\s*\);/);
  // Neither is a press: the background group's list stays as it is (R5, #93106).
  assert.match(code, /const fold = \(\) => untrack\(\(\) => props\.room\)\.fold\("queued"\);/);
  // Shown only with rows; the section and its one button, as the background group's line.
  assert.match(code, /<Show when=\{props\.items\.length > 0\}>\s*<section class="th-qnext" aria-label=\{t\("composer\.box\.queued"\)\} onFocusIn=\{onFocusIn\} onFocusOut=\{onFocusOut\} data-open=\{open\(\) \? "" : undefined\}>/);
  const btn = code.slice(code.indexOf("<button"), code.indexOf("</button>"));
  assert.match(btn, /type="button"/);
  assert.match(btn, /class="th-qnext-h"/);
  assert.match(btn, /aria-expanded=\{open\(\) \? "true" : "false"\}/);
  assert.match(btn, /aria-controls=\{open\(\) \? id : undefined\}/);
  // Pressed: folded, open where one whole row has room, else its sheet; and it says so before (R3, #91990).
  assert.match(code, /const press = \(\) => \{\s*if \(open\(\)\) props\.room\.press\("queued", false\);\s*else if \(props\.room\.fits\(\)\) props\.room\.press\("queued", true\);\s*else setSheet\(true\);\s*\};/);
  assert.match(btn, /onClick=\{press\}/);
  assert.match(btn, /aria-haspopup=\{!open\(\) && !props\.room\.fits\(\) \? "dialog" : undefined\}/);
  // One icon, the chevron (no clock), then the word and the count, always (its rows are hidden while folded), in one
  // run of text with a space between, so the line and its accessible name say "Queued 2", never "Queued2".
  assert.match(btn, /<Ic i="i-chev" class="ic s chv" \/>\s*(?:\{\/\*[^*]*\*\/\}\s*)?<span class="th-qnext-t">\s*\{t\("composer\.box\.queued"\)\} <span class="th-qnext-n num">\{props\.items\.length\}<\/span>\s*<\/span>/);
  assert.doesNotMatch(code, /i-clock/);
  assert.equal(code.split("<Ic ").length, 2, "one icon in the section");
  // Open: the rows, keyed, in the list the button controls.
  assert.match(code, /<Show when=\{open\(\)\}>\s*<div class="th-qnext-l" id=\{id\} ref=\{\(el\) => \(list = el\)\}>\s*<For each=\{props\.items\} keyed=\{\(t\) => t\.key\}>\s*\{\(t\) => props\.row\(t\)\}\s*<\/For>\s*<\/div>\s*<\/Show>/);
  // The foot holds no live region and no role (ui-sdk keeps those live behind a modal): background-tray-live.test.mjs.
  assert.doesNotMatch(code, /\brole=|aria-live/);
  assert.doesNotMatch(code, /data-k/);
});

test("QueuedNext.tsx: a focused row that leaves hands the focus to the line, the section going hands it to the composer", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const code = readFileSync(resolve(here, "../src/thread/QueuedNext.tsx"), "utf8").replace(/^\s*\/\/[^\n]*$/gm, "");
  const fn = (from) => code.slice(code.indexOf(from), code.indexOf("\n  };\n", code.indexOf(from)) + 4);
  // The row the focus is on, by its data-q, else the line.
  const focusIn = fn("const onFocusIn = ");
  assert.match(focusIn, /closest\?\.\("\[data-q\]"\)/);
  assert.match(focusIn, /focused = row \? row\.getAttribute\("data-q"\) : "head";/);
  // Kept while the focused element leaves the page with the focus in it, so the list's change can hand it on.
  const focusOut = fn("const onFocusOut = ");
  assert.match(focusOut, /if \(to && \(e\.currentTarget as Element\)\.contains\(to\)\) return;/);
  // Blink says focusout from inside removeChild, the node still connected: with nothing to go to, it is read a moment
  // later (review P2-3). Run as written, with a removal, a move to plain text and the window going away.
  const js = focusOut
    .replace("const onFocusOut = (e: FocusEvent) =>", "return (e) =>")
    .replace(/ as (Node|Element)( \| null)?/g, "");
  const blur = ({ to = null, inside = false, removed, active = null }) => {
    const from = { isConnected: true };
    const queue = [];
    const st = { focused: "q1" };
    const doc = { activeElement: active === "from" ? from : active };
    const handler = new Function("st", "queueMicrotask", "document", `let focused = st.focused; const h = (${js.replace(/^return /, "")}); return { h, get: () => focused };`);
    const run = handler(st, (f) => queue.push(f), doc);
    run.h({ relatedTarget: to, currentTarget: { contains: () => inside }, target: from });
    const sync = run.get();
    if (removed) from.isConnected = false;
    if (active === "body") doc.activeElement = { body: true };
    queue.forEach((f) => f());
    return { sync, after: run.get() };
  };
  assert.deepEqual(blur({ removed: true, active: "from" }), { sync: "q1", after: "q1" }, "removed with the focus in it (Blink, still connected when said): kept for the hand-off");
  assert.deepEqual(blur({ removed: false, active: "body" }), { sync: "q1", after: null }, "moved to plain text: let go, a moment later");
  assert.deepEqual(blur({ removed: false, active: "from" }), { sync: "q1", after: "q1" }, "the window or app away, still focused: kept");
  assert.deepEqual(blur({ to: {}, inside: true }), { sync: "q1", after: "q1" }, "to another control inside: kept");
  assert.deepEqual(blur({ to: {}, inside: false }), { sync: null, after: null }, "to a control outside: let go at once");
  // Run the hand-off as written, against a list that changes.
  const at = code.indexOf("createEffect(\n    () => props.items.map((i) => i.key).join(\" \"),");
  assert.ok(at >= 0, "the hand-off effect");
  const body = code.slice(code.indexOf("() => {", code.indexOf("),", at)), code.indexOf("\n    },\n  );", at) + 6);
  const run = (focused, items) => {
    const said = [];
    const head = { focus: () => said.push("head") };
    const props = { items: items.map((key) => ({ key })), onGone: () => said.push("composer") };
    const queue = [];
    const st = { focused };
    new Function("props", "head", "queueMicrotask", "st", `let focused = st.focused; (${body})(); st.focused = focused;`)(props, head, (f) => queue.push(f), st);
    queue.forEach((f) => f());
    return { said, focused: st.focused };
  };
  assert.deepEqual(run("q1", ["q1", "q2"]), { said: [], focused: "q1" }, "still there: nothing moves");
  assert.deepEqual(run("q1", ["q2"]), { said: ["head"], focused: null }, "the focused row left: the line");
  assert.deepEqual(run("q1", []), { said: ["composer"], focused: null }, "the section went: the composer");
  assert.deepEqual(run("head", ["q2"]), { said: [], focused: "head" }, "on the line with rows left: kept");
  assert.deepEqual(run("head", []), { said: ["composer"], focused: null }, "on the line, the section gone: the composer");
  assert.deepEqual(run(null, []), { said: [], focused: null }, "the focus elsewhere: never taken");
});

test("Thread.tsx: a waiting row is marked data-q-wait beside its data-q, and its heading says Queued", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const fn = (name) => {
    const at = src.indexOf(`function ${name}(`);
    return src.slice(at, src.indexOf("\n}\n", at));
  };
  const marks = 'data-k={props.queued ? undefined : props.turn.key} data-q={props.queued ? props.turn.key : undefined} data-q-wait={props.waiting ? "" : undefined}';
  for (const name of ["SystemMessage", "AgentMessage"]) {
    const body = fn(name);
    assert.match(body, /waiting\?: boolean/, `${name} takes waiting`);
    assert.ok(body.includes(marks), `${name} marks a waiting row`);
  }
  // The headings, as the rows build them (the expressions read from the source, run here).
  const sys = fn("SystemMessage");
  const heading = /const heading = \(\) => (sysHeading\([^\n]*\));/.exec(sys)?.[1];
  assert.ok(heading, "SystemMessage's heading");
  const head = (summary, waiting) => new Function("props", "sysHeading", `return ${heading};`)({ turn: { summary }, waiting }, sysHeading);
  assert.equal(head("Scheduled wake fired", true), "Queued system message: Scheduled wake fired");
  assert.equal(head("", true), "Queued system message");
  assert.equal(head("Scheduled wake fired", false), "System message: Scheduled wake fired");
  assert.equal(head("", undefined), "System message");
  const ag = fn("AgentMessage");
  const said = /const said = \(\) => \{\n([\s\S]*?)\n  \};/.exec(ag)?.[1];
  assert.ok(said, "AgentMessage's said");
  const say = (name, waiting, batch) => new Function("props", "known", "batch", "names", "t", said)({ waiting }, () => name, () => batch, () => "Docs sweep, API review", t);
  assert.equal(say("Docs sweep", true), "Queued agent message from Docs sweep");
  assert.equal(say("", true), "Queued agent message");
  assert.equal(say("Docs sweep", false), "Agent message from Docs sweep");
  assert.equal(say("", false), "Agent message");
  // Several agents' messages in one row: how many, and all who sent them, never the first sender's name alone.
  assert.equal(say("Docs sweep", true, SEVERAL), "3 queued agent messages from Docs sweep, API review");
  assert.equal(say("Docs sweep", false, SEVERAL), "3 agent messages from Docs sweep, API review");
});

// What a turn takes together (`coalesce_peers`) and could not finish is put back in the queue as one message: `by` is
// the first sender's alone, `coalesced_from` says everyone's.
const COMBINED = "[Combined 3 queued updates from 2 agent threads (oldest to newest \u2014 later updates supersede earlier ones; none from the member):]\n\n--- Update 1/3 \u00b7 \"Lead\" \u00b7 2026-12-26 15:18:45Z ---\nOne";

test("a queued message that holds several agents' says so (`batch`), never the first sender's alone; one sender's stays theirs", () => {
  const now = Date.now();
  const drawn = (more, by = OTHER) => {
    const [row] = inlinePendingFor("t-batch", [], [q("failed-1", COMBINED, by, now, more)], "running", now, true, 0, null, true);
    forget("t-batch");
    return row;
  };
  const several = drawn({ coalesced_ids: ["b", "c"], coalesced_from: [OTHER, THIRD] });
  assert.deepEqual([several.kind, several.batch, several.qid, several.nextTurn], ["agent", SEVERAL, "failed-1", true]);
  assert.equal(several.text, COMBINED, "its words whole: whose each is stands in them");
  // One this device may not know (the hub leaves its id out) still counts, and is named by no one else's.
  assert.deepEqual(drawn({ coalesced_ids: ["b"], coalesced_from: [OTHER, { kind: "thread" }] }).batch, { messages: 2, from: [PEER, ""] });
  // Several from one agent are that agent's; a message alone, or one from an older hub, says nothing of it.
  for (const more of [{ coalesced_ids: ["b", "c"], coalesced_from: [OTHER] }, { coalesced_ids: [], coalesced_from: [] }, { coalesced_ids: null, coalesced_from: null }, {}]) {
    const one = drawn(more);
    assert.deepEqual([one.kind, one.senderThread, "batch" in one], ["agent", PEER, false], J(more));
  }
});

test("messages a turn took together are one row at once: those the first now holds are never drawn beside it", () => {
  const T = "t-batch-take";
  const now = Date.now();
  const three = [q("a", "One", OTHER, now), q("b", "Two", THIRD, now), q("c", "Three", OTHER, now)];
  assert.deepEqual(keys(inlinePendingFor(T, [], three, "warm", now)), ["qt-a", "qt-b", "qt-c"]);
  const one = q("a", COMBINED, OTHER, now, { coalesced_ids: ["b", "c"], coalesced_from: [OTHER, THIRD] });
  const taken = inlinePendingFor(T, [], [one], "running", now + 10, true, 0, "a");
  assert.deepEqual([keys(taken), taken[0].batch], [["qt-a"], SEVERAL]);
  // Handed over: still one row, until its copy comes.
  assert.deepEqual(keys(inlinePendingFor(T, [], [], "running", now + 20)), ["qt-a"]);
  assert.deepEqual(inlinePendingFor(T, [agentCopy(1, COMBINED, PEER, now + 20)], [], "running", now + 30), []);
  forget(T);
});

// A turn took them together and failed before this device saw it take them: what comes back holds them all, under a new
// id (`failed-`), the first one's own named by no list. Its sender and the moment it was sent say which it is.
test("messages put back as one are drawn once, whatever of the hop this device saw", () => {
  const now = Date.now();
  const a = q("a", "One", OTHER, now - 50);
  const b = q("b", "Two", THIRD, now - 40);
  const back = (more = {}) => q("failed-1", COMBINED, OTHER, now - 50, { coalesced_ids: ["b"], coalesced_from: [OTHER, THIRD], ...more });
  const run = (...steps) => {
    const T = "t-batch-back";
    let xs = [];
    steps.forEach((queued, i) => (xs = inlinePendingFor(T, [], queued, "running", now + i * 10, true, 0, null, true)));
    forget(T);
    return keys(xs);
  };
  assert.deepEqual(run([a, b], [back()]), ["qt-failed-1"], "a, b, then put back");
  assert.deepEqual(run([a, b], [], [back()]), ["qt-failed-1"], "a, b, none, then put back");
  assert.deepEqual(run([a, b], [], [back()], [back()]), ["qt-failed-1"], "and drawn again");
  assert.deepEqual(run([a, b], [{ ...a, text: COMBINED, coalesced_ids: ["b"], coalesced_from: [OTHER, THIRD] }], [], [back()]), ["qt-failed-1"], "every step");
  // Several of one agent's are no `batch`, and come back the same way.
  const b1 = q("b", "Two", OTHER, now - 40);
  for (const steps of [[[a, b1], [back({ coalesced_from: [OTHER] })]], [[a, b1], [], [back({ coalesced_from: [OTHER] })]]]) assert.deepEqual(run(...steps), ["qt-failed-1"], "one agent's");
  // Shown in the transcript already: its row there is the one.
  assert.deepEqual(run([a, b], [], [back({ in_transcript: true })]), []);
  // Another message a turn took, no part of it, is kept until its copy comes: another sender's, or sent at another time.
  assert.deepEqual(run([a, b, q("c", "Three", THIRD, now - 50)], [], [back()]), ["qt-c", "qt-failed-1"]);
  assert.deepEqual(run([a, b, q("c", "Three", OTHER, now - 30)], [], [back()]), ["qt-c", "qt-failed-1"]);
});

const LEAD = `"Lead" (reviewer, ${PEER})`;
const DOCS = `"Docs sweep" (${THIRD.thread})`;
const AT = "2026-12-26 15:18:4";
/** As `coalesce_peers` writes several messages into one. */
const combined = (...parts) =>
  `[Combined ${parts.length} queued updates from 2 agent threads (oldest to newest — later updates supersede earlier ones; none from the member):]` +
  parts.map(([who, words], i) => `\n\n--- Update ${i + 1}/${parts.length} · ${who} · ${AT}${i}Z ---\n${words}`).join("");
const at = (i) => Date.parse(`2026-12-26T15:18:4${i}Z`);

test("batchParts: 3 messages from 2 agents, each its sender's, the oldest first, with none of the lines around them", () => {
  const text = combined([LEAD, "One\n\nmore of it"], [DOCS, "> --- Update 3/3 · \"Lead\" ---\nTwo"], [LEAD, "Three"]);
  assert.deepEqual(B.batchParts(text, 3, SEVERAL.from), [
    { thread: PEER, title: "Lead", at: at(0), text: "One\n\nmore of it" },
    { thread: THIRD.thread, title: "Docs sweep", at: at(1), text: "> --- Update 3/3 · \"Lead\" ---\nTwo" },
    { thread: PEER, title: "Lead", at: at(2), text: "Three" },
  ]);
  // A sender with no title the hub may say: its role and id, or its id alone.
  const bare = B.batchParts(combined([`(reviewer, ${PEER})`, "One"], [THIRD.thread, ""]), 2, SEVERAL.from);
  assert.deepEqual(bare?.map((p) => [p.thread, p.title, p.text]), [[PEER, "", "One"], [THIRD.thread, "", ""]]);
});

test("batchParts: a title that spells another thread's id, or a whole line's end, names no one else", () => {
  const title = `Lead (${THIRD.thread}) · 2026-01-01 00:00:00Z ---`;
  const parts = B.batchParts(combined([`"${title}" (${PEER})`, "One"], [DOCS, "Two"]), 2, SEVERAL.from);
  assert.deepEqual(parts?.map((p) => [p.thread, p.title, p.at]), [[PEER, title, at(0)], [THIRD.thread, "Docs sweep", at(1)]]);
});

test("batchParts: a part from a thread the queue does not name, and nothing is read", () => {
  const text = combined([LEAD, "One"], [DOCS, "Two"]);
  assert.equal(B.batchParts(text, 2, [PEER, "thr_01ARZ3NDEKTSV4RRFFQ69G5FAZ"]), null);
  assert.equal(B.batchParts(text, 2, [PEER, ""]), null, "nor from one this device may not know");
});

test("batchParts: a part missing, out of order or cut short, and nothing is read", () => {
  const text = combined([LEAD, "One"], [DOCS, "Two"], [LEAD, "Three"]);
  assert.equal(B.batchParts(text, 4, SEVERAL.from), null, "fewer than the queue says");
  assert.equal(B.batchParts(text.replace("--- Update 2/3", "--- Update 4/3"), 3, SEVERAL.from), null);
  assert.equal(B.batchParts(text.replace(`${AT}1Z ---`, "yesterday ---"), 3, SEVERAL.from), null);
  assert.equal(B.batchParts(text.slice(0, text.lastIndexOf("\n")), 3, SEVERAL.from), null, "its last line with no words after it");
  for (const words of ["", "Review is done.", COMBINED]) assert.equal(B.batchParts(words, 3, SEVERAL.from), null, J(words));
});

test("batchParts: words joined on since stay in sight: drawn as written; a sender's own such line, quoted, does not stop it", () => {
  const text = combined([LEAD, "One"], [DOCS, "Two"]);
  assert.equal(B.batchParts(`${text}\n\n--- Update sent later · Abdullah (member) · ${AT}9Z ---\nStop`, 2, SEVERAL.from), null);
  assert.equal(B.batchParts(combined([LEAD, "> --- Update sent later · me ---"], [DOCS, "Two"]), 2, SEVERAL.from)?.length, 2);
});

test("Thread.tsx: a row of several agents' messages is \"Agent messages\", how many and who from; opened, each is its sender's", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const src = readFileSync(resolve(here, "../src/thread/Thread.tsx"), "utf8");
  const fn = (name) => {
    const from = src.indexOf(`function ${name}(`);
    assert.ok(from >= 0, `no ${name}`);
    return src.slice(from, src.indexOf("\n}\n", from));
  };
  const body = fn("AgentMessage");
  assert.match(body, /useAgentName\(\(\) => \(!batch\(\) && props\.turn\.senderThread\) \|\| null\);/, "the first sender is not looked up as the row's");
  assert.match(body, /<Show when=\{!props\.open && line\(\)\}>\s*<span class="sys-pv">\{line\(\)\}<\/span>/, "its senders where a first line stands, while folded");
  assert.match(body, /const line = \(\) => \(batch\(\) \? names\(\) : preview\(\)\);/);
  assert.match(body, /<Show when=\{!batch\(\) && sender\(\) !== null\}>/, "no one sender's thread to open");
  assert.match(body, /<RemoveQueued onRemove=\{props\.onRemove\} all=\{batch\(\)\?\.messages\} \/>/);
  // Its name, its tag and its senders, as the source builds them, run here.
  const nameOf = /const name = \(\) => ([^\n]*);/.exec(body)?.[1];
  const tagOf = /const shownRole = \(\) => \{\n([\s\S]*?)\n  \};/.exec(body)?.[1];
  const namesOf = /const names = \(\) => \{\n([\s\S]*?)\n  \};/.exec(body)?.[1];
  assert.ok(nameOf && tagOf && namesOf, "AgentMessage's name, tag and names");
  const args = (batch) => [() => batch, () => "Docs sweep", () => "Docs sweep", () => "Reviewer", t];
  const name = (batch) => new Function("batch", "known", "title", "roleName", "t", `return ${nameOf};`)(...args(batch));
  const tag = (batch) => new Function("batch", "known", "title", "roleName", "t", tagOf)(...args(batch));
  assert.deepEqual([name(SEVERAL), tag(SEVERAL)], ["Agent messages", "3"]);
  assert.deepEqual([name(undefined), tag(undefined)], ["Docs sweep", "Reviewer"], "one sender's as before");
  assert.match(src, /const NAMED = 3;/);
  const names = (...known) => new Function("batch", "first", "NAMED", "t", namesOf)(() => ({ messages: 9, from: known }), [0, 1, 2].map((i) => ({ known: () => known[i] ?? "" })), 3, t);
  assert.equal(names("Docs sweep", "API review"), "Docs sweep, API review");
  assert.equal(names("Docs sweep", "", "Release notes"), "Docs sweep, Agent, Release notes");
  assert.equal(names("Docs sweep", "API review", "Release notes", "d", "e", "f", "g"), "Docs sweep, API review, Release notes +4");
  // Opened: read apart only where the queue says it holds several, else drawn as before.
  assert.match(body, /return several \? batchParts\(props\.turn\.text, several\.messages, several\.from\) : null;/);
  assert.equal(src.split("batchParts(").length, 2, "read nowhere else, never from a transcript's words alone");
  const parts = fn("AgentParts");
  assert.match(parts, /<EntityChip kind="thread" id=\{p\.thread\} sure label=\{p\.title \|\| t\("thread\.pane\.agent"\)\} \/>\s*<Stamp at=\{p\.at\} \/>/, "who and when, in local time, never hidden as the row's is (sys-ts)");
  assert.ok(parts.indexOf("<Said ") < parts.indexOf("moreTags().length") && parts.indexOf("moreTags().length") < parts.indexOf("<SentFiles "), "each message's words, then the tags and files left, once");
  // Its Remove takes them all, and says so.
  const said = /const said = \(\) => ([^\n]*);/.exec(fn("RemoveQueued"))?.[1];
  const remove = (all) => new Function("props", "t", `return ${said};`)({ all }, t);
  assert.deepEqual([remove(3), remove(undefined)], ["Remove all 3 from queue", "Remove from queue"]);
});

test("thread-unified.css: the Queued section is a flat hairline, its rows never overlap, a waiting name stays legible", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const css = readFileSync(resolve(here, "../src/design/thread-unified.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  // A rule by its whole selector, never the tail of a longer one (`:is(.phn,.phw) .tray{` is not `.tray{`).
  const rule = (sel) => {
    let at = -1;
    for (let i = css.indexOf(sel + "{"); i >= 0; i = css.indexOf(sel + "{", i + 1))
      if (i === 0 || /[\n}]/.test(css[i - 1])) {
        at = i;
        break;
      }
    assert.ok(at >= 0, `no rule for ${sel}`);
    return css.slice(at + sel.length + 1, css.indexOf("}", at));
  };
  const decls = (body) => body.split(";").filter(Boolean);
  const sec = rule(".th .th-qnext");
  // Queued and the background group stand on the thread's one reading rail (--th-x), the composer's width (#30693,
  // #40067: no legacy 8px start inset): their hairlines run where the composer does and their lines start where
  // "Ran a step" and the Desk's "Thinking" do.
  for (const d of ["display:grid", "min-width:0", "max-width:none", "margin:0", "border-top:1px solid var(--line,var(--control-g))"]) assert.ok(decls(sec).includes(d), d);
  for (const d of ["display:grid", "max-width:none", "margin:0", "border-top:1px solid var(--line,var(--control-g))"]) assert.ok(decls(rule(".tray")).includes(d), `.tray ${d}`);
  assert.doesNotMatch(sec + rule(".tray"), /max-width:760px|margin:0 auto/, "no centred 760px box of their own");
  // On a phone the foot is inset by --phx, as the transcript, the Desk and the composer are; the rail is theirs.
  assert.equal(rule(".bd .app.r27.phn>.th>.th-foot"), "padding-inline:var(--phx)");
  assert.doesNotMatch(sec + rule(".tray"), /margin:0 0 0 8px/, "no legacy 8px start inset on Queued or the background group");
  // A Stop beside the group's line ends on the rail's end edge, as the composer's send does.
  assert.ok(decls(rule(".tray-stop")).includes("margin-inline-end:0"), ".tray-stop margin-inline-end:0");
  // One hairline over Queued and the background group while Queued is folded; open, its rows end on one of their own.
  assert.match(rule(".th .th-qnext+.tray"), /^border-top:0$/);
  assert.match(rule(".th .th-qnext[data-open]+.tray"), /^border-top:1px solid var\(--line,var\(--control-g\)\)$/);
  // Its line is the group's line: height, padding, type, colour, hover, focus ring and the chevron's turn.
  const head = rule(".th .th-qnext-h");
  const tray = rule(".tray-h");
  // No inset of their own (neither draws a hover fill, as .fold): their chevrons start on the rail.
  for (const d of ["align-items:center", "gap:8px", "min-height:32px", "margin:0", "padding:0", "border:0", "background:none", "color:var(--text-2)", "font:var(--t-ui)", "cursor:pointer", "text-align:start"]) {
    assert.ok(decls(tray).includes(d), `.tray-h ${d}`);
    assert.ok(decls(head).includes(d), `.th-qnext-h ${d}`);
  }
  assert.equal(rule(".th .th-qnext-h:hover"), rule(".tray-h:hover"));
  assert.equal(rule(".th .th-qnext-h:focus-visible"), rule(".tray-h:focus-visible"));
  assert.equal(rule('.th .th-qnext-h[aria-expanded="true"] .chv'), rule('.tray-h[aria-expanded="true"] .chv'));
  assert.match(css, /:is\(\.phn,\.phw\) \.th \.th-qnext-h\{min-height:44px\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\.th \.th-qnext-h\{min-height:44px\}\}/);
  assert.match(css, /@media \(prefers-reduced-motion:reduce\)\{[^}]*\.th \.th-qnext-h \.chv[^}]*\{transition:none\}\}/);
  // Open, the list scrolls inside itself as the group's does.
  const list = rule(".th .th-qnext-l");
  // Sized by the shell's height (--app-h, the keyboard taken out), never vh (review P2-2).
  for (const d of ["--_l:min(264px,calc(var(--app-h,100dvh) * 0.34),var(--foot-one,100dvh))", "max-height:var(--_l)", "overflow-y:auto", "overscroll-behavior:contain", "padding:0 0 4px"]) assert.ok(decls(list).includes(d), d);
  assert.doesNotMatch(list, /\d+vh\b/, "no vh: it ignores the keyboard");
  assert.match(css, /:is\(\.phn,\.phw\) \.th \.th-qnext-l\{--_l:min\(308px,calc\(var\(--app-h,100dvh\) \* 0\.34\),var\(--foot-one,100dvh\)\)\}/);
  // Queued and the group both open share the foot's room: each list half as tall (review P2-2).
  assert.equal(rule(".th>.th-foot:has(>.th-qnext[data-open]):has(>.tray[data-open]) :is(.th-qnext-l,.tray-l)"), "--_l:min(132px,var(--foot-two,100dvh))");
  assert.equal(rule(":is(.phn,.phw) .th>.th-foot:has(>.th-qnext[data-open]):has(>.tray[data-open]) :is(.th-qnext-l,.tray-l)"), "--_l:min(154px,var(--foot-two,100dvh))");
  // The group's own, the same way: its share of the shell's height, never the window's (the keys leave `vh` as it was).
  for (const [sel, px] of [[".tray-l", 264], [":is(.phn,.phw) .tray-l", 308]]) assert.ok(rule(sel).includes(`--_l:min(${px}px,calc(var(--app-h,100dvh) * 0.4),var(--foot-one,100dvh))`), sel);
  assert.ok(decls(rule(".tray-l")).includes("max-height:var(--_l)"));
  // What it has room for: the thread under its header as measured, one list open or each of two (R2, #91987).
  assert.match(rule(".th>.th-foot"), /--_foot-r:calc\(var\(--th-h,100cqh\) - var\(--th-top,105px\) - 205px - /);
  for (const p of ["one", "two"]) assert.ok(css.includes(`@property --foot-${p}{syntax:"<length>";inherits:true;initial-value:0px}`), `--foot-${p} reads as a length`);
  // A phone's list is whole 56px rows, then 32px of the next where there is room, going out while there is more (D2).
  const phoneList = ":is(.phn,.phw) .th>.th-foot :is(.th-qnext-l,.tray-l)";
  assert.ok(css.includes(`@supports (max-height:round(down,1px,1px)){\n  ${phoneList}{max-height:calc(round(down,var(--_l),56px) + min(round(down,mod(var(--_l),56px),32px),round(down,var(--_l),56px)))}`));
  assert.match(rule(`${phoneList}[data-fade]`), /mask-image:linear-gradient\(to bottom,var\(--text\) calc\(100% - 24px\),transparent\)/);
  assert.equal(rule(phoneList), "padding-bottom:0;scrollbar-width:none");
  // The list clips at its edge: a row's own ring is drawn inside it, as .tray-r's (review P2-1).
  assert.equal(rule(".th .th-qnext-l :is(.sys-btn,.sys-go):focus-visible"), "outline-offset:-2px");
  assert.match(rule(".tray-r:focus-visible"), /outline-offset:-2px/);
  assert.doesNotMatch(sec, /background|box-shadow|border-radius/, "no card");
  assert.match(rule(".th .th-qnext-h"), /color:var\(--text-2\)/);
  // The count takes the line's colour, so the hover brightens both together, as .tray-n (review M1).
  assert.doesNotMatch(rule(".th .th-qnext-n"), /color/);
  assert.doesNotMatch(rule(".tray-n"), /color/);
  assert.doesNotMatch(rule(".th .th-qnext-n"), /background/);
  // The flow's `.act+.act{margin-top:-12px}` is undone inside the list: it has no 12px gap to pull back.
  assert.match(css, /\.th \.act\+\.act,\.th \.ag>\.act\+\.act\{margin-top:-12px\}/);
  assert.match(rule(".th .th-qnext-l>.act+.act"), /margin-top:0/);
  assert.match(rule(".th .th-qnext-l"), /gap:0/);
  assert.match(rule(".th .th-qnext-l>.sys"), /overflow-wrap:anywhere/);
  // Quieter by colour, never by opacity (4.5:1), the name and its tag alike (M4); full again under the pointer on a
  // fold that opens, or open. A row with nothing to open (`.sys-still`) stays flat under the pointer (M6).
  const OPEN_END = "[data-open] :is(.sys-who,.sys-tag){";
  const wait = rule(".th .sys[data-q-wait] :is(.sys-who,.sys-tag)");
  assert.equal(wait, "color:var(--text-2)");
  assert.doesNotMatch(css.slice(css.indexOf(".th .th-qnext{"), css.indexOf(OPEN_END)), /opacity/);
  assert.equal(rule(".th .sys[data-q-wait] .fold.sys-btn:hover :is(.sys-who,.sys-tag),.th .sys[data-q-wait][data-open] :is(.sys-who,.sys-tag)"), "color:var(--text)");
  assert.doesNotMatch(css, /\.th \.sys\[data-q-wait\] \.sys-btn:hover/, "never any .sys-btn: a still row stays flat");
  // Both lists fade at an edge they can still scroll to, with no bar over their rows' chevrons, only where the engine
  // can drive it by their scroll: elsewhere they keep the bar.
  const fade = css.slice(css.indexOf("@supports (animation-timeline:scroll()){"), css.indexOf(".th :is(.th-qnext-l,.tray-l)::-webkit-scrollbar{display:none}"));
  assert.match(fade, /^@supports \(animation-timeline:scroll\(\)\)\{\s*\.th :is\(\.th-qnext-l,\.tray-l\)\{scrollbar-width:none;/);
  assert.match(fade, /[^-]mask-image:linear-gradient\(to bottom,transparent,#000 var\(--rail-s\),#000 calc\(100% - var\(--rail-e\)\),transparent\);/);
  assert.match(fade, /animation:rail-fade linear both;animation-timeline:scroll\(self block\)\}/);
  // Tokens only: no hue in the section's rules (a mask's #000 is how much shows, never a colour).
  const block = css.slice(css.indexOf(".th .th-qnext{"), css.indexOf("}", css.indexOf(OPEN_END)) + 1).replace(/mask-image:[^;]*;/g, "");
  assert.doesNotMatch(block, /#[0-9a-f]{3,8}\b|rgb|hsl|orange/i);
});

test("lag: a row its turn took, its copy in, is not drawn from the queue again however late the queue lets go (#56057)", () => {
  for (const [kind, by, copy] of [["sys", ROUTINE, sysCopy], ["agent", OTHER, (seq, text, at) => agentCopy(seq, text, PEER, at)]]) {
    const t = `t-lag-inline-${kind}`;
    const now = Date.now();
    const TEXT = "Look at the inbox";
    const r1 = q("r1", TEXT, by, now);
    const r2 = q("r2", TEXT, by, now + 100);
    const key = (id) => (kind === "sys" ? `qy-${id}` : `qt-${id}`);
    const look = (turns, queued, state, ms, taking = null) => keys(inlinePendingFor(t, turns, queued, state, now + ms, true, 0, taking, state === "running"));
    const turns = [ag(5, now - 5_000)];
    assert.deepEqual(look(turns, [r1, r2], "running", 200, "r1"), [key("r1"), key("r2")]);
    turns.push(copy(6, TEXT, now + 300));
    assert.deepEqual(look(turns, [r1, r2], "running", 400, "r1"), [key("r2")], "its copy stands for it");
    assert.deepEqual(look(turns, [r1, r2], "running", 400 + AHEAD_MS + 500, "r1"), [key("r2")], "past the beat");
    for (let i = 0; i < 20; i++) turns.push(ag(7 + i, now + 4_000 + i));
    assert.deepEqual(look(turns, [r1, r2], "warm", 30_000), [key("r2")], "its turn over, the queue still behind");
    assert.deepEqual(look(turns, [r2], "running", 45_000), [key("r2")], "let go: no ghost, and its twin still waits");
    assert.deepEqual(look(turns, [r2], "running", 45_000 + AHEAD_MS + 500), [key("r2")]);
    forget(t);
  }
});

/** One look at a thread as Thread.tsx takes it: the member's bubbles, the strip's head, then the inline rows' keys. */
const inlineLook = async (t, turns, queued, state, now, { taking = null, since = 0, unsaid = false } = {}) => {
  pendingFor(t, turns, queued, state, false, now, true, 0, taking, null, since, unsaid);
  pending.aheadOfQueue(t, turns, queued, now, taking, since, unsaid);
  const out = keys(inlinePendingFor(t, turns, queued, state, now, true, 0, taking, state === "running", false, since, unsaid));
  await settle();
  return out;
};

test("lag: the second of two same rows stays drawn when its turn takes it, the first out of the queue before its copy (P2-1)", async () => {
  for (const [kind, by, copy] of [["sys", ROUTINE, sysCopy], ["agent", OTHER, (seq, text, at) => agentCopy(seq, text, PEER, at)]]) {
    // The second turn a while after the first, or right behind it (within the clocks' room).
    for (const [gap, reopen] of [[60_000, false], [2_000, false], [2_000, true]]) {
      const t = `t-lag-pair-${kind}-${gap}-${reopen}`;
      const now = Date.now();
      const TEXT = "Look at the inbox";
      const r1 = q("r1", TEXT, by, now);
      const r2 = q("r2", TEXT, by, now + 100);
      const [k1, k2] = ["r1", "r2"].map((id) => (kind === "sys" ? `qy-${id}` : `qt-${id}`));
      const turns = [ag(5, now - 5_000)];
      assert.deepEqual(await inlineLook(t, turns, [r1, r2], "running", now + 200, { taking: "r1", since: now + 150 }), [k1, k2]);
      assert.deepEqual(await inlineLook(t, turns, [r2], "running", now + 300, { since: now + 150 }), [k1, k2], "the first held for its copy");
      turns.push(copy(6, TEXT, now + 400));
      assert.deepEqual(await inlineLook(t, turns, [r2], "running", now + 500, { since: now + 150 }), [k2], "its copy came");
      turns.push(ag(7, now + 600));
      if (reopen) forget(t);
      const since = now + 500 + gap;
      for (const ms of [10, 1_000, AHEAD_MS + 1_000, 60_000]) assert.deepEqual(await inlineLook(t, turns, [r2], "running", since + ms, { taking: "r2", since }), [k2], `${kind}: taken, at ${ms}`);
      turns.push(copy(8, TEXT, since + 60_100));
      assert.deepEqual(await inlineLook(t, turns, [r2], "running", since + 60_200, { taking: "r2", since }), [], "its own copy");
      assert.deepEqual(await inlineLook(t, turns, [r2], "warm", since + 90_000), [], "the queue behind");
      forget(t);
    }
  }
});

test("lag: one agent's words never hide another's same words queued just after (P2-1)", async () => {
  const t = "t-lag-agents";
  const now = Date.now();
  const A = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAX";
  const b1 = q("b1", "Done", OTHER, now + 5_000);
  const turns = [ag(5, now - 5_000), agentCopy(6, "Done", A, now), ag(7, now + 1_000)];
  for (const ms of [5_100, 6_000, 20_000]) assert.deepEqual(await inlineLook(t, turns, [b1], "running", now + ms, { taking: "b1", since: now + 5_050 }), ["qt-b1"], `at ${ms}`);
  turns.push(agentCopy(8, "Done", PEER, now + 20_100));
  assert.deepEqual(await inlineLook(t, turns, [b1], "running", now + 20_200, { taking: "b1", since: now + 5_050 }), []);
  forget(t);
});

test("lag: a guessed turn leaves an inline row waiting behind a same copy in sight, but for a beat (P2-2 B)", async () => {
  const t = "t-lag-inline-carry";
  const now = Date.now();
  const r2 = q("r2", "Look at the inbox", ROUTINE, now - 60_100);
  const turns = [ag(5, now - 70_000), sysCopy(6, "Look at the inbox", now - 60_000), ag(7, now - 50_000)];
  await inlineLook(t, turns, [r2], "running", now, { taking: "r2", since: now, unsaid: true });
  assert.deepEqual(await inlineLook(t, turns, [r2], "running", now + AHEAD_MS + 100, { taking: "r2", since: now, unsaid: true }), ["qy-r2"]);
  assert.deepEqual(await inlineLook(t, turns, [r2], "running", now + 600_000, { taking: "again-1", since: now }), ["qy-r2"]);
  assert.deepEqual(await inlineLook(t, turns, [r2], "warm", now + 601_000), ["qy-r2"]);
  forget(t);
});

/** A turn's part that ended (blocks.ts): its last piece at `end`, its end mark's seq. */
const over = (seq, end) => ({ ...ag(seq, end - 100), end, live: false, ended: seq + 1 });

test("lag: the same row again, its turn begun just after an earlier one's copy came, is drawn on a device that saw neither (R1)", async () => {
  for (const [kind, by, copy] of [["sys", ROUTINE, sysCopy], ["agent", OTHER, (seq, text, at) => agentCopy(seq, text, PEER, at)]]) {
    for (const gap of [3_000, 9_000]) {
      const t = `t-lag-inline-near-${kind}-${gap}`;
      const now = Date.now();
      const TEXT = "Look at the inbox";
      const r2 = q("r2", TEXT, by, now - 1_000);
      const key = kind === "sys" ? "qy-r2" : "qt-r2";
      const since = now + gap;
      const turns = [ag(5, now - 5_000), copy(6, TEXT, now), over(7, since - 300)];
      for (const ms of [50, 1_000, 60_000]) assert.deepEqual(await inlineLook(t, turns, [r2], "running", since + ms, { taking: "r2", since }), [key], `${kind}: taken, at ${ms}`);
      assert.deepEqual(await inlineLook(t, turns, [], "running", since + 61_000, { since }), [key], "out of the queue, its copy still to come");
      turns.push(copy(9, TEXT, since + 61_100));
      assert.deepEqual(await inlineLook(t, turns, [], "running", since + 61_200, { since }), [], "its own copy");
      forget(t);
    }
  }
});

test("lag: a row answered before this device looked is not drawn from the queue once its turn is over (R2)", async () => {
  const now = Date.now();
  const r1 = q("r1", "Look at the inbox", ROUTINE, now);
  const turns = [ag(5, now - 5_000), sysCopy(6, r1.text, now + 100), over(7, now + 5_000)];
  const t = "t-lag-inline-late";
  for (const ms of [0, AHEAD_MS + 100, 45_000]) assert.deepEqual(await inlineLook(t, turns, [r1], "warm", now + 6_000 + ms), [], `the queue behind, at ${ms}`);
  assert.deepEqual(await inlineLook(t, turns, [], "warm", now + 52_000), [], "let go: no ghost");
  forget(t);
  // One seen to wait beside that copy while another message's turn ran is drawn still once that turn is over.
  const u = "t-lag-inline-waits";
  for (const ms of [0, AHEAD_MS + 100]) await inlineLook(u, turns, [r1], "running", now + 6_000 + ms, { taking: "again-1", since: now + 5_900 });
  assert.deepEqual(await inlineLook(u, turns, [r1], "warm", now + 20_000), ["qy-r1"]);
  forget(u);
  // One an open ask keeps from starting, or that waits longer than any queue is behind, is drawn too.
  const v = "t-lag-inline-blocked";
  const look = (ms, blocked) => keys(inlinePendingFor(v, turns, [r1], "warm", now + 6_000 + ms, true, 0, null, false, blocked));
  assert.deepEqual(look(0, false), []);
  assert.deepEqual(look(AHEAD_MS + 100, true), ["qy-r1"], "blocked");
  assert.deepEqual(look(GIVE_UP_MS + 100, false), ["qy-r1"], "never hidden for good");
  forget(v);
});

test("lag: a row put back after its turn failed is drawn after the beat, on a device that saw none of it (R2)", async () => {
  const t = "t-lag-inline-put-back";
  const now = Date.now();
  const back = q("failed-1", "Look at the inbox", ROUTINE, now + 1_200);
  const turns = [ag(5, now - 5_000), sysCopy(6, back.text, now), over(7, now + 1_200)];
  await inlineLook(t, turns, [back], "warm", now + 5_000);
  for (const ms of [AHEAD_MS + 100, 60_000]) assert.deepEqual(await inlineLook(t, turns, [back], "warm", now + 5_000 + ms), ["qy-failed-1"], `at ${ms}`);
  forget(t);
});

test("lag: a row's copy and its turn's end first seen together, the node's clock behind: not drawn again (R1)", async () => {
  const now = Date.now();
  const r1 = q("r1", "Look at the inbox", ROUTINE, now - 1_000);
  const r2 = q("r2", "And the calendar", ROUTINE, now - 500);
  const before = [ag(5, now - 60_000)];
  const turns = [...before, sysCopy(6, r1.text, now - 4_700), over(7, now - 2_700)];
  const start = async (t, queued) => assert.deepEqual(await inlineLook(t, before, queued, "running", now + 50, { taking: "r1", since: now }), queued.map((m) => `qy-${m.id}`));
  // The next turn runs by then.
  const t = "t-lag-inline-batch-next";
  await start(t, [r1, r2]);
  for (const ms of [100, 60_000]) assert.deepEqual(await inlineLook(t, turns, [r2], "running", now + 4_000 + ms, { taking: "r2", since: now + 4_000 }), ["qy-r2"], `the next turn's alone, at ${ms}`);
  forget(t);
  // The row still says its own runs; then that none does, the queue still behind.
  const u = "t-lag-inline-batch-row";
  await start(u, [r1]);
  for (const ms of [3_000, 30_000]) assert.deepEqual(await inlineLook(u, turns, [r1], "running", now + ms, { taking: "r1", since: now }), [], `the row behind, at ${ms}`);
  for (const ms of [31_000, 45_000]) assert.deepEqual(await inlineLook(u, turns, [r1], "warm", now + ms), [], `the queue behind, at ${ms}`);
  assert.deepEqual(await inlineLook(u, turns, [], "warm", now + 46_000), [], "let go");
  forget(u);
});

test("lag: a row's copy that came just before the row said it taken, the node's clock behind: not drawn again (R1)", async () => {
  // This device's clock with the hub's, or behind it too.
  for (const device of [0, -300, -2_000]) {
    const t = `t-lag-inline-row-trails-${device}`;
    const now = Date.now();
    const r1 = q("r1", "Look at the inbox", ROUTINE, now - 50);
    const before = [ag(5, now - 60_000)];
    const landed = [...before, sysCopy(6, r1.text, now + 60 - 5_000)];
    const turns = [...landed, over(7, now + 4_000 - 5_000)];
    const look = (xs, queued, state, ms, more) => inlineLook(t, xs, queued, state, now + device + ms, more);
    const taken = { taking: "r1", since: now };
    assert.deepEqual(await look(before, [r1], "warm", -20), ["qy-r1"]);
    // Its turn began at `now`: its copy is here first, then the row, trailing.
    await look(landed, [r1], "warm", 100);
    assert.deepEqual(await look(landed, [r1], "running", 300, taken), [], "said");
    assert.deepEqual(await look(turns, [r1], "running", 4_100, taken), [], `${device}: answered, the row behind`);
    for (const ms of [4_300, 8_000, 19_000]) assert.deepEqual(await look(turns, [r1], "warm", ms), [], `${device}: the queue behind, at ${ms}`);
    assert.deepEqual(await look(turns, [], "warm", 19_100), [], "let go");
    forget(t);
  }
});

test("lag: two same rows, both copies in before the row says the first taken: each keeps its own (n1)", async () => {
  const t = "t-lag-inline-two-copies";
  const S = Date.now();
  const r1 = q("r1", "Look at the inbox", ROUTINE, S - 60);
  const r2 = q("r2", "Look at the inbox", ROUTINE, S - 40);
  const turns = [ag(5, S - 60_000)];
  await inlineLook(t, turns, [r1, r2], "warm", S - 20);
  turns.push(sysCopy(6, r1.text, S + 60 - 5_000));
  await inlineLook(t, turns, [r1, r2], "warm", S + 100);
  turns.push(over(7, S + 4_060 - 5_000));
  await inlineLook(t, turns, [r1, r2], "warm", S + 4_100);
  turns.push(sysCopy(9, r2.text, S + 4_260 - 5_000));
  await inlineLook(t, turns, [r1, r2], "warm", S + 4_300);
  await inlineLook(t, turns, [r1, r2], "running", S + 4_500, { taking: "r1", since: S });
  turns.push(over(10, S + 6_000 - 5_000));
  for (const ms of [8_700, 11_000, 15_000]) assert.deepEqual(await inlineLook(t, turns, [r2], "running", S + ms, { taking: "r2", since: S + 4_200 }), [], `the second, at ${ms}`);
  forget(t);
});

test("lag: the row trails a row's whole answer, the node's clock behind and this device's a little: not drawn again (n2)", async () => {
  const t = "t-lag-inline-long-trail";
  const S = Date.now();
  const r1 = q("r1", "Look at the inbox", ROUTINE, S - 50);
  const before = [ag(5, S - 60_000)];
  const landed = [...before, sysCopy(6, r1.text, S + 60 - 5_000)];
  const turns = [...landed, over(7, S + 4_060 - 5_000)];
  const look = (xs, queued, state, ms, more) => inlineLook(t, xs, queued, state, S - 300 + ms, more);
  await look(before, [r1], "warm", -20);
  await look(landed, [r1], "warm", 100);
  await look(turns, [r1], "warm", 4_100);
  for (const ms of [8_000, 11_000]) assert.deepEqual(await look(turns, [r1], "running", ms, { taking: "r1", since: S }), [], `the row, at ${ms}`);
  for (const ms of [12_100, 26_000]) assert.deepEqual(await look(turns, [r1], "warm", ms), [], `the queue behind, at ${ms}`);
  forget(t);
});
