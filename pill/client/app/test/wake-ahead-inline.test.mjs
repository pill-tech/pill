// A wake the sync layer draws ahead of the hub (thread/pending.ts `inlinePendingFor` over sync's `wakeEdits`): an ask
// answered or dismissed with a note, a deliverable's notes sent, drawn on the thread that is told at once as the hub's
// message waiting in its queue (`local`). It hands over to the hub's own copy with no row drawn twice (queued, joined
// into a told message still waiting, or steered into a running turn), and leaves no ghost when its command is refused.
// The summaries are the same for the row drawn ahead and the hub's (thread/systemMessage.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

const [pending, sys, predict] = await loadMany(["thread/pending", "thread/systemMessage", "../../sync/src/predict"]);
const { inlinePendingFor, isInlineQueued, pendingFor, droppedHere, drawnAsSent, forget, takesNow, turnSince, turnTakes, turnUnsaid } = pending;
const { summarizeSystemMessage, templateSummary } = sys;

const ME = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const D = "del_01ARZ3NDEKTSV4RRFFQ69G5FA1";
const byHub = { kind: "hub" };
const keys = (xs) => xs.map((x) => x.key);
const sysCopy = (seq, text, at) => ({ kind: "sys", key: `y${seq}`, summary: "System update", text, at, from: { kind: "system" } });
const ag = (seq, at) => ({ kind: "ag", key: `t${seq}`, head: `t${seq}`, blocks: [], at, end: at, live: true, harness: null, model: null, how: null, error: null, ended: null });

const ANSWER_HEAD = "The member answered your ask \u201cShip it?\u201d";
const ANSWERED = `What happened:\n- ${ANSWER_HEAD}:\n  If you still need something from them, raise a new ask.`;
const HUBS_ANSWER = `What happened:\n- ${ANSWER_HEAD}:\n  - Ship it?: yes\n  If you still need something from them, raise a new ask.`;
const DISMISSED_LINE = "The member dismissed your ask \u201cDeploy?\u201d (ask_d) with a note:\n  Not now.\n  Dismissing is not an answer; do not treat it as approval. Act on the note above, or raise a new ask if you still need a decision.";
const NOTES = `1 note on deliverable "Plan" (${D}) came from a person's review:\n1. Fix the intro`;
const NOTES_HEAD = `(${D}) came from a person's review:`;

/** The device's own copy of a wake, as sync's `wakeEdits` draws it. */
const ahead = (cmd, text, heads, at) => ({ id: `${cmd}:${ME}`, text, by: byHub, at, local: true, cmd, heads });
const hubs = (id, text, at) => ({ id, text, by: byHub, at, mentions: [] });

test("drawn inline as the hub's row it will be, never in the Queued strip, never taken off the queue from here", () => {
  const t = "t-ahead-drawn";
  const now = Date.now();
  const q = ahead("cmd_a1", ANSWERED, [ANSWER_HEAD], now);
  assert.equal(isInlineQueued(q, t), true);
  const [row, ...rest] = inlinePendingFor(t, [], [q], "running", now);
  assert.equal(rest.length, 0);
  assert.deepEqual([row.kind, row.key, row.summary, row.text], ["sys", `qy-cmd_a1:${ME}`, "Ask was answered", ANSWERED]);
  assert.equal(row.qid, undefined, "the hub knows no message by its id");
  // Never the member's bubble, nor a send's predicted id.
  assert.deepEqual(pendingFor(t, [], [q], "running", false, now), []);
  forget(t);
});

test("the hub's told message comes in its place: drawn once, from the hub's row alone", () => {
  const t = "t-ahead-swap";
  const now = Date.now();
  inlinePendingFor(t, [], [ahead("cmd_a2", ANSWERED, [ANSWER_HEAD], now)], "running", now);
  // The batch with the hub's row: the local copy gone, the hub's told message (other words, another id) in.
  const out = inlinePendingFor(t, [], [hubs("told:01", HUBS_ANSWER, now + 50)], "asleep", now + 60);
  assert.deepEqual(keys(out), ["qy-told:01"]);
  assert.equal(out[0].summary, "Ask was answered");
  // Nothing kept for the local copy afterwards either.
  assert.deepEqual(keys(inlinePendingFor(t, [], [hubs("told:01", HUBS_ANSWER, now + 50)], "asleep", now + 5_000)), ["qy-told:01"]);
  forget(t);
});

test("joined into the hub's told message still waiting: that one row, never the local copy beside it", () => {
  const t = "t-ahead-join";
  const now = Date.now();
  const checkIn = "What happened:\n- Check-in: look over running work.";
  const local = ahead("cmd_d1", `What happened:\n- ${DISMISSED_LINE}`, [DISMISSED_LINE], now);
  assert.deepEqual(keys(inlinePendingFor(t, [], [hubs("told:00", checkIn, now - 10), local], "queued", now)), ["qy-told:00", `qy-cmd_d1:${ME}`]);
  const joined = hubs("told:00", `${checkIn}\n- ${DISMISSED_LINE}`, now - 10);
  const out = inlinePendingFor(t, [], [joined], "queued", now + 50);
  assert.deepEqual(keys(out), ["qy-told:00"]);
  assert.equal(out[0].summary, "Hive check-in and 1 more");
  forget(t);
});

test("a refused command leaves no ghost: gone with no copy and no turn to steer it into", () => {
  const t = "t-ahead-refused";
  const now = Date.now();
  inlinePendingFor(t, [], [ahead("cmd_r1", ANSWERED, [ANSWER_HEAD], now)], "running", now);
  // Refused: the overlay is rebuilt without it, the thread asleep again as the copy has it.
  assert.deepEqual(inlinePendingFor(t, [], [], "asleep", now + 50), []);
  forget(t);

  // Its caller says it was refused (`droppedHere` with the command's id): gone at once, even while a turn runs.
  const u = "t-ahead-dropped";
  inlinePendingFor(u, [], [ahead("cmd_r2", NOTES, [NOTES_HEAD], now)], "running", now);
  droppedHere("cmd_r2");
  assert.deepEqual(inlinePendingFor(u, [], [], "running", now + 50), []);
  forget(u);
});

test("steered into a running turn: kept until the turn's copy comes, then drawn from the transcript alone", () => {
  const t = "t-ahead-steer";
  const now = Date.now();
  const before = [ag(1, now - 5_000)];
  inlinePendingFor(t, before, [ahead("cmd_s1", ANSWERED, [ANSWER_HEAD], now)], "running", now);
  // The answer came: no told message queued (the hub steered it), the turn still running, its copy not written yet.
  assert.deepEqual(keys(inlinePendingFor(t, before, [], "running", now + 50)), [`qy-cmd_s1:${ME}`]);
  // The steer's copy lands in the transcript: the kept row lets go of it.
  const withCopy = [...before, sysCopy(2, HUBS_ANSWER, now + 80)];
  assert.deepEqual(inlinePendingFor(t, withCopy, [], "running", now + 100), []);
  assert.deepEqual(inlinePendingFor(t, withCopy, [], "running", now + 200), []);
  forget(t);

  // Its copy in the transcript while the queue still has the local one (the steer before the answer): drawn once.
  const u = "t-ahead-steer-early";
  inlinePendingFor(u, [ag(1, now - 5_000)], [ahead("cmd_s2", ANSWERED, [ANSWER_HEAD], now)], "running", now);
  const early = [ag(1, now - 5_000), sysCopy(2, HUBS_ANSWER, now + 10)];
  assert.deepEqual(inlinePendingFor(u, early, [ahead("cmd_s2", ANSWERED, [ANSWER_HEAD], now)], "running", now + 20), []);
  forget(u);
});

test("a device clock 30s ahead of the hub's: the steered copy still takes the wake's place, never drawn beside it", () => {
  const hub = Date.now();
  const device = hub + 30_000;
  // The transcript as read when the wake is first drawn (its last seq 1); the wake stamped by the device's clock.
  const before = [ag(1, hub - 5_000)];
  const t = "t-ahead-skew";
  inlinePendingFor(t, before, [ahead("cmd_k1", ANSWERED, [ANSWER_HEAD], device)], "running", device);
  // Steered before the answer: its copy, stamped by the hub 29s "before" the wake was drawn, already in.
  const steered = [...before, sysCopy(2, HUBS_ANSWER, hub + 1_000)];
  assert.deepEqual(inlinePendingFor(t, steered, [ahead("cmd_k1", ANSWERED, [ANSWER_HEAD], device)], "running", device + 50), [], "hidden by its copy");
  // The answer is in, the local copy gone: nothing kept, nothing drawn twice.
  assert.deepEqual(inlinePendingFor(t, steered, [], "running", device + 100), []);
  forget(t);

  // Steered after the answer took the local copy away: kept until the copy lands, then gone at once.
  const u = "t-ahead-skew-late";
  inlinePendingFor(u, before, [ahead("cmd_k2", ANSWERED, [ANSWER_HEAD], device)], "running", device);
  assert.deepEqual(keys(inlinePendingFor(u, before, [], "running", device + 50)), [`qy-cmd_k2:${ME}`]);
  const late = [...before, sysCopy(2, HUBS_ANSWER, hub + 2_000)];
  assert.deepEqual(inlinePendingFor(u, late, [], "running", device + 100), []);
  forget(u);

  // An older row of the same words, in the transcript before the wake was first seen, is never its copy.
  const v = "t-ahead-skew-old";
  const old = [ag(1, hub - 5_000), sysCopy(2, HUBS_ANSWER, hub - 1_000)];
  assert.deepEqual(keys(inlinePendingFor(v, old, [ahead("cmd_k3", ANSWERED, [ANSWER_HEAD], device)], "running", device)), [`qy-cmd_k3:${ME}`]);
  forget(v);
});

test("first seen before the transcript was read: a steered copy already in once it is read takes its place at once", () => {
  const now = Date.now();
  const t = "t-ahead-preload";
  const q = ahead("cmd_p1", ANSWERED, [ANSWER_HEAD], now);
  // Not read yet: drawn, and no mark of where the transcript stands taken (none is known).
  assert.deepEqual(keys(inlinePendingFor(t, [], [q], "running", now, false)), [`qy-cmd_p1:${ME}`]);
  // Read now, the steer's copy already in it: never marked after it (`AHEAD_SKEW_MS` instead), so it hides the wake.
  const read = [ag(1, now - 5_000), sysCopy(2, HUBS_ANSWER, now + 10)];
  assert.deepEqual(inlinePendingFor(t, read, [q], "running", now + 50), [], "hidden by its copy, not kept for 10s");
  assert.deepEqual(inlinePendingFor(t, read, [], "running", now + 100), []);
  forget(t);

  // An older row of the same words, stamped more than the clocks may differ before the wake was drawn, is never its copy.
  const u = "t-ahead-preload-old";
  const r = ahead("cmd_p2", ANSWERED, [ANSWER_HEAD], now);
  inlinePendingFor(u, [], [r], "running", now, false);
  const old = [ag(1, now - 120_000), sysCopy(2, HUBS_ANSWER, now - 90_000)];
  assert.deepEqual(keys(inlinePendingFor(u, old, [r], "running", now + 50)), [`qy-cmd_p2:${ME}`]);
  forget(u);

  // First seen once the transcript was read: marked then, as before (an older copy of the same words is not its own).
  const v = "t-ahead-read-first";
  const before = [ag(1, now - 5_000), sysCopy(2, HUBS_ANSWER, now - 1_000)];
  const w = ahead("cmd_p3", ANSWERED, [ANSWER_HEAD], now);
  assert.deepEqual(keys(inlinePendingFor(v, before, [w], "running", now)), [`qy-cmd_p3:${ME}`]);
  assert.deepEqual(keys(inlinePendingFor(v, before, [w], "running", now + 50)), [`qy-cmd_p3:${ME}`]);
  forget(v);
});

test("first seen before the transcript was read, the device's clock 90s ahead of the hub's: a copy steered in after the read takes its place", () => {
  const hub = Date.now();
  const device = hub + 90_000;
  const before = [ag(1, hub - 5_000)];
  // Still queued when the copy lands: marked at the first read (as first seen before it), the copy after that mark.
  const t = "t-ahead-preload-skew";
  const q = ahead("cmd_ps1", ANSWERED, [ANSWER_HEAD], device);
  assert.deepEqual(keys(inlinePendingFor(t, [], [q], "running", device, false)), [`qy-cmd_ps1:${ME}`]);
  assert.deepEqual(keys(inlinePendingFor(t, before, [q], "running", device + 10)), [`qy-cmd_ps1:${ME}`], "no copy yet");
  // Stamped by the hub 89s "before" the wake was drawn: past `AHEAD_SKEW_MS`, known by the mark alone.
  const steered = [...before, sysCopy(2, HUBS_ANSWER, hub + 1_000)];
  assert.deepEqual(inlinePendingFor(t, steered, [q], "running", device + 50), [], "hidden by its copy");
  assert.deepEqual(inlinePendingFor(t, steered, [], "running", device + 100), [], "nothing kept once the answer is in");
  forget(t);

  // Out of the queue (the answer in) after the read, the copy steered in later: let go of at once, not kept 10s.
  const u = "t-ahead-preload-skew-late";
  const r = ahead("cmd_ps2", ANSWERED, [ANSWER_HEAD], device);
  inlinePendingFor(u, [], [r], "running", device, false);
  inlinePendingFor(u, before, [r], "running", device + 10);
  assert.deepEqual(keys(inlinePendingFor(u, before, [], "running", device + 50)), [`qy-cmd_ps2:${ME}`]);
  const late = [...before, sysCopy(2, HUBS_ANSWER, hub + 2_000)];
  assert.deepEqual(inlinePendingFor(u, late, [], "running", device + 100), []);
  forget(u);

  // Out of the queue before the transcript was read: marked at the first read all the same.
  const v = "t-ahead-preload-skew-gone";
  const w = ahead("cmd_ps3", ANSWERED, [ANSWER_HEAD], device);
  inlinePendingFor(v, [], [w], "running", device, false);
  assert.deepEqual(keys(inlinePendingFor(v, [], [], "running", device + 10, false)), [`qy-cmd_ps3:${ME}`]);
  assert.deepEqual(keys(inlinePendingFor(v, before, [], "running", device + 50)), [`qy-cmd_ps3:${ME}`], "no copy yet");
  const later = [...before, sysCopy(2, HUBS_ANSWER, hub + 3_000)];
  assert.deepEqual(inlinePendingFor(v, later, [], "running", device + 100), []);
  forget(v);

  // Out of the queue in the very read that first reads the transcript: marked at that read, not the next (the copy's).
  const z = "t-ahead-preload-skew-gone-at-read";
  const g = ahead("cmd_ps5", ANSWERED, [ANSWER_HEAD], device);
  inlinePendingFor(z, [], [g], "running", device, false);
  assert.deepEqual(keys(inlinePendingFor(z, before, [], "running", device + 10)), [`qy-cmd_ps5:${ME}`], "no copy yet");
  const landed = [...before, sysCopy(2, HUBS_ANSWER, hub + 3_000)];
  assert.deepEqual(inlinePendingFor(z, landed, [], "running", device + 50), [], "hidden by its copy, never drawn twice");
  forget(z);

  // An older row of the same words, in the transcript at the first read and stamped long before, is never its copy.
  const x = "t-ahead-preload-skew-old";
  const y = ahead("cmd_ps4", ANSWERED, [ANSWER_HEAD], device);
  inlinePendingFor(x, [], [y], "running", device, false);
  const old = [ag(1, hub - 5_000), sysCopy(2, HUBS_ANSWER, hub - 1_000)];
  assert.deepEqual(keys(inlinePendingFor(x, old, [y], "running", device + 50)), [`qy-cmd_ps4:${ME}`]);
  assert.deepEqual(keys(inlinePendingFor(x, old, [y], "running", device + 100)), [`qy-cmd_ps4:${ME}`]);
  forget(x);

  // Out of the queue in the very read that first reads the transcript, an older row of the same words already in it:
  // marked at that read (no earlier), so the row is never taken as its copy, at that read nor after it.
  const o = "t-ahead-preload-skew-gone-at-read-old";
  const h = ahead("cmd_ps6", ANSWERED, [ANSWER_HEAD], device);
  inlinePendingFor(o, [], [h], "running", device, false);
  const older = [ag(1, hub - 5_000), sysCopy(2, HUBS_ANSWER, hub - 1_000)];
  assert.deepEqual(keys(inlinePendingFor(o, older, [], "running", device + 10)), [`qy-cmd_ps6:${ME}`], "the older row is not its copy");
  assert.deepEqual(keys(inlinePendingFor(o, older, [], "running", device + 50)), [`qy-cmd_ps6:${ME}`], "still not, once held");
  const copied = [...older, sysCopy(3, HUBS_ANSWER, hub + 3_000)];
  assert.deepEqual(inlinePendingFor(o, copied, [], "running", device + 100), [], "hidden by its own copy");
  forget(o);

  // Out of the queue before the transcript was read, an older row of the same words already in it at the first read:
  // marked at that read (no earlier), so the row is never taken as its copy, at that read nor after it.
  const p = "t-ahead-preload-skew-gone-old";
  const k = ahead("cmd_ps7", ANSWERED, [ANSWER_HEAD], device);
  inlinePendingFor(p, [], [k], "running", device, false);
  assert.deepEqual(keys(inlinePendingFor(p, [], [], "running", device + 10, false)), [`qy-cmd_ps7:${ME}`]);
  const prior = [ag(1, hub - 5_000), sysCopy(2, HUBS_ANSWER, hub - 1_000)];
  assert.deepEqual(keys(inlinePendingFor(p, prior, [], "running", device + 50)), [`qy-cmd_ps7:${ME}`], "the older row is not its copy");
  assert.deepEqual(keys(inlinePendingFor(p, prior, [], "running", device + 100)), [`qy-cmd_ps7:${ME}`], "still not, once held");
  const own = [...prior, sysCopy(3, HUBS_ANSWER, hub + 3_000)];
  assert.deepEqual(inlinePendingFor(p, own, [], "running", device + 150), [], "hidden by its own copy");
  forget(p);
});

test("a wake that woke the thread is drawn where its turn will take it, not after a live end; behind a running turn, after it", () => {
  const now = Date.now();
  const woke = { ...ahead("cmd_w1", ANSWERED, [ANSWER_HEAD], now), woke: true };
  const [first] = inlinePendingFor("t-ahead-woke", [], [woke], "running", now, true, 0, null, true);
  assert.equal(first.nextTurn, undefined);
  forget("t-ahead-woke");
  const [behind] = inlinePendingFor("t-ahead-behind", [], [ahead("cmd_w2", ANSWERED, [ANSWER_HEAD], now)], "running", now, true, 0, null, true);
  assert.equal(behind.nextTurn, true);
  forget("t-ahead-behind");
});

/** An answer that carries the member's direct word to the asker (`ask.rs::carries_word`), and one that carries none. */
const WORD = { spec: { kind: "text" }, value: { kind: "text", text: "yes" } };
const NO = { spec: { kind: "approve" }, value: { kind: "no" } };
/** The thread's row as the sync layer draws it once the member answers its ask, the hub not heard from yet. */
const answered = (t, row, cmd, now, { spec, value } = WORD) => {
  const rows = { ask: { ask_a: { id: "ask_a", state: "open", title: "Ship it?", thread: t, parts: [{ id: "p", required: true, spec }] } }, thread: { [t]: { id: t, ...row } } };
  const edits = predict.PREDICT["ask.answer"]({ ask: "ask_a", part: "p", value }, { id: cmd, member: "mem_me", now, get: (k, id) => rows[k]?.[id], all: (k) => Object.entries(rows[k] ?? {}) });
  return edits.find((e) => e.kind === "thread").row;
};
/** What Thread.tsx draws of a thread's row: as sent, inline (in the flow, or for a later turn), and listed as Queued. */
const drawnOf = (t, turns, row, now) => {
  const { queued, state } = row;
  const taking = turnTakes(row);
  const sent = pendingFor(t, turns, queued, state, takesNow(state, t, [], false, false, queued.length), now, true, 0, taking, null, turnSince(row), turnUnsaid(row));
  const inline = inlinePendingFor(t, turns, queued, state, now, true, 0, taking, state === "running", false, turnSince(row), turnUnsaid(row));
  return {
    sent: sent.map((x) => x.qid),
    flow: keys(inline.filter((x) => !x.nextTurn)),
    next: keys(inline.filter((x) => x.nextTurn)),
    strip: queued.filter((q) => !isInlineQueued(q, t) && !drawnAsSent(sent, q)).map((q) => q.id),
  };
};
const mine = (id, text, at) => ({ id, text, by: { kind: "member", member: "mem_me" }, at, mentions: [] });

test("a member's message waiting on an idle thread stays drawn as sent as its ask is answered, the wake behind it for a later turn", () => {
  const t = "t-ahead-behind-mine";
  const now = Date.now();
  const idle = { state: "warm", queued: [mine("msg_1", "Next.", now - 500)] };
  assert.deepEqual(drawnOf(t, [], idle, now), { sent: ["msg_1"], flow: [], next: [], strip: [] });
  const row = answered(t, idle, "cmd_u1", now + 10);
  assert.equal(turnTakes(row), "msg_1");
  const ahead = { sent: ["msg_1"], flow: [], next: [`qy-cmd_u1:${t}`], strip: [] };
  assert.deepEqual(drawnOf(t, [], row, now + 20), ahead, "never dropped to Queued");
  // However long the hub is away: past `SETTLE_MS`, still the turn's.
  assert.deepEqual(drawnOf(t, [], row, now + 30_000), ahead);
  // The hub's own row: its told message in the wake's place, nothing else moved.
  const hub = { state: "running", turn_unsaid: true, running_since: now + 40, queued: [idle.queued[0], hubs("told:u1", HUBS_ANSWER, now + 40)] };
  assert.deepEqual(drawnOf(t, [], hub, now + 30_050), { ...ahead, next: ["qy-told:u1"] });
  forget(t);
});

/** Another agent's message, as the hub queues it: never joined with what the hub tells. */
const agents = (id, text, at) => ({ id, text, by: { kind: "thread", thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FB0" }, at, mentions: [] });
const CHECK_IN = "What happened:\n- Check-in: look over running work.";

test("another agent's message heading an idle thread's queue is the one the woken turn takes, the wake behind it", () => {
  const t = "t-ahead-behind-agent";
  const now = Date.now();
  const row = answered(t, { state: "warm", queued: [agents("q_peer", "Done here.", now - 500)] }, "cmd_u2", now);
  assert.deepEqual(drawnOf(t, [], row, now), { sent: [], flow: ["qt-q_peer"], next: [`qy-cmd_u2:${t}`], strip: [] });
  forget(t);
});

test("the hub's told message heading an idle thread's queue: the wake joins it, so the woken turn takes both", () => {
  // `hub.rs::told_open_for`; `record/tests/ask_answered_wakes.rs`, `an_answer_joining_a_told_message_still_waiting_...`.
  const t = "t-ahead-joins-head";
  const now = Date.now();
  const told = hubs("told:h0", CHECK_IN, now - 500);
  const row = answered(t, { state: "warm", queued: [told] }, "cmd_j1", now, NO);
  assert.deepEqual(drawnOf(t, [], row, now), { sent: [], flow: ["qy-told:h0", `qy-cmd_j1:${t}`], next: [], strip: [] });
  // The hub's: one row, in the flow still.
  const joined = { state: "running", turn_unsaid: true, running_since: now + 30, queued: [hubs("told:h0", `${CHECK_IN}${HUBS_ANSWER.slice("What happened:".length)}`, now - 500)] };
  assert.deepEqual(drawnOf(t, [], joined, now + 40), { sent: [], flow: ["qy-told:h0"], next: [], strip: [] });
  forget(t);

  // A message between the two changes nothing: the newest told one waiting is still the head.
  const u = "t-ahead-joins-head-past";
  const past = answered(u, { state: "warm", queued: [told, agents("q_peer", "Done here.", now - 400)] }, "cmd_j2", now, NO);
  assert.deepEqual(drawnOf(u, [], past, now), { sent: [], flow: ["qy-told:h0", `qy-cmd_j2:${u}`], next: ["qt-q_peer"], strip: [] });
  forget(u);

  // Two told ones wait: it joins the newest, which is not the head.
  const v = "t-ahead-joins-newest";
  const two = answered(v, { state: "warm", queued: [told, agents("q_peer", "Done here.", now - 400), hubs("told:h1", CHECK_IN, now - 300)] }, "cmd_j3", now, NO);
  assert.deepEqual(drawnOf(v, [], two, now), { sent: [], flow: ["qy-told:h0"], next: ["qt-q_peer", "qy-told:h1", `qy-cmd_j3:${v}`], strip: [] });
  forget(v);
});

test("the wake joins the hub's told message only where both carry the same member's word, or neither carries one", () => {
  // `hub.rs::same_word`, whichever came first: told apart, it waits for a turn of its own behind the one that starts.
  const now = Date.now();
  const word = (member) => ({ directed_by: { member, depth: 0, root_thread: "thr_x" } });
  for (const [i, [why, head, answer, joins]] of [
    ["neither", {}, NO, true],
    ["the same member's", word("mem_me"), WORD, true],
    ["the same member's, passed down", { directed_by: { member: "mem_me", depth: 2 } }, WORD, true],
    ["his answer behind what carries none", {}, WORD, false],
    ["one that carries none behind his word", word("mem_me"), NO, false],
    ["his answer behind another member's word", word("mem_other"), WORD, false],
  ].entries()) {
    const t = `t-ahead-word-${i}`;
    const told = { ...hubs("told:w0", CHECK_IN, now - 500), ...head };
    const row = answered(t, { state: "warm", queued: [told] }, "cmd_v1", now, answer);
    const wake = `qy-cmd_v1:${t}`;
    assert.deepEqual(drawnOf(t, [], row, now), { sent: [], flow: joins ? ["qy-told:w0", wake] : ["qy-told:w0"], next: joins ? [] : [wake], strip: [] }, why);
    // The hub's row in its place: told apart, its own message where the wake was drawn, nothing moved.
    if (!joins) {
      const hub = { state: "running", turn_unsaid: true, running_since: now + 30, queued: [told, { ...hubs("told:w1", HUBS_ANSWER, now + 30), directed_by: row.queued[1].directed_by }] };
      assert.deepEqual(drawnOf(t, [], hub, now + 40), { sent: [], flow: ["qy-told:w0"], next: ["qy-told:w1"], strip: [] }, why);
    }
    forget(t);
  }

  // Only the newest told message is weighed: one of another word is never passed over for an older one of the same.
  const u = "t-ahead-word-newest";
  const past = answered(u, { state: "warm", queued: [{ ...hubs("told:w2", CHECK_IN, now - 500), ...word("mem_me") }, hubs("told:w3", CHECK_IN, now - 400)] }, "cmd_v2", now);
  assert.deepEqual(drawnOf(u, [], past, now), { sent: [], flow: ["qy-told:w2"], next: ["qy-told:w3", `qy-cmd_v2:${u}`], strip: [] });
  forget(u);
});

test("two wakes drawn ahead, one with the member's word and one without: the second waits for a turn of its own", () => {
  const now = Date.now();
  const word = { directed_by: { member: "mem_me", depth: 0 } };
  for (const [i, [first, second]] of [[word, {}], [{}, word]].entries()) {
    const t = `t-ahead-word-two-${i}`;
    const one = { ...ahead("cmd_x1", ANSWERED, [ANSWER_HEAD], now), ...first };
    const two = { ...ahead("cmd_x2", `What happened:\n- ${DISMISSED_LINE}`, [DISMISSED_LINE], now + 10), ...second, woke: true };
    assert.deepEqual(drawnOf(t, [], { state: "running", turn_unsaid: true, queued: [one, two] }, now + 20), { sent: [], flow: [`qy-cmd_x1:${ME}`], next: [`qy-cmd_x2:${ME}`], strip: [] });
    forget(t);
  }
});

test("a hub's message that is not a told one, or came on a channel, is joined by nothing: the wake behind it waits", () => {
  // Answered No, which carries no member's word: nothing but what the head is keeps the wake out of it.
  const now = Date.now();
  for (const [i, head] of [hubs("wake:w0", "Your wake fired.", now - 500), { ...hubs("told:h0", CHECK_IN, now - 500), via: "iMessage" }].entries()) {
    const t = `t-ahead-not-joined-${i}`;
    const drawn = drawnOf(t, [], answered(t, { state: "warm", queued: [head] }, "cmd_o1", now, NO), now);
    assert.deepEqual(drawn.next, [`qy-cmd_o1:${t}`]);
    forget(t);
  }
});

test("a told message of a routine's run is joined by nothing the member did: the wake waits behind it, or joins the newest unmarked one", () => {
  // `hub.rs::same_mark`: a member's answer is no routine's doing.
  const now = Date.now();
  const marked = (id, at) => ({ ...hubs(id, CHECK_IN, at), from_routine: "rtn_01ARZ3NDEKTSV4RRFFQ69G5FC0" });
  const t = "t-ahead-routine-head";
  const row = answered(t, { state: "warm", queued: [marked("told:r0", now - 500)] }, "cmd_k1", now);
  assert.deepEqual(drawnOf(t, [], row, now), { sent: [], flow: ["qy-told:r0"], next: [`qy-cmd_k1:${t}`], strip: [] });
  // The hub's: a told message of its own, where the wake was drawn.
  const hub = { state: "running", turn_unsaid: true, running_since: now + 30, queued: [row.queued[0], hubs("told:k1", HUBS_ANSWER, now + 30)] };
  assert.deepEqual(drawnOf(t, [], hub, now + 40), { sent: [], flow: ["qy-told:r0"], next: ["qy-told:k1"], strip: [] });
  forget(t);

  // One of a routine's run behind an unmarked one is passed over: the wake joins the unmarked one, at the head.
  const u = "t-ahead-routine-behind";
  const past = answered(u, { state: "warm", queued: [hubs("told:h0", CHECK_IN, now - 500), marked("told:r1", now - 400)] }, "cmd_k2", now, NO);
  assert.deepEqual(drawnOf(u, [], past, now), { sent: [], flow: ["qy-told:h0", `qy-cmd_k2:${u}`], next: ["qy-told:r1"], strip: [] });
  forget(u);
});

test("what a thread is told of the items it owns is joined by nothing: the wake waits behind it, or joins the newest told message beside it", () => {
  // `hub.rs::is_owner_message`, known by its last line: the hub's own words, so a change to them there fails here.
  const rust = readFileSync(new URL("../../../crates/record/src/hub.rs", import.meta.url), "utf8");
  const react = /const OWNER_REACT_LINE: &str = "([^"]+)";/.exec(rust)?.[1];
  assert.ok(react, "OWNER_REACT_LINE in hub.rs");
  const now = Date.now();
  const owner = (id, at) => hubs(id, `What happened:\n- Filed, and nobody has it: Fix the intro (\`itm_01ARZ3NDEKTSV4RRFFQ69G5FD0\`)\n- ${react}`, at);
  const t = "t-ahead-owner-head";
  const row = answered(t, { state: "warm", queued: [owner("told:o0", now - 500)] }, "cmd_p1", now, NO);
  assert.deepEqual(drawnOf(t, [], row, now), { sent: [], flow: ["qy-told:o0"], next: [`qy-cmd_p1:${t}`], strip: [] });
  // The hub's: a told message of its own, where the wake was drawn.
  const hub = { state: "running", turn_unsaid: true, running_since: now + 30, queued: [row.queued[0], hubs("told:p1", HUBS_ANSWER, now + 30)] };
  assert.deepEqual(drawnOf(t, [], hub, now + 40), { sent: [], flow: ["qy-told:o0"], next: ["qy-told:p1"], strip: [] });
  forget(t);

  // Behind another told message it is passed over: the wake joins that one, at the head.
  const u = "t-ahead-owner-behind";
  const past = answered(u, { state: "warm", queued: [hubs("told:h0", CHECK_IN, now - 500), owner("told:o1", now - 400)] }, "cmd_p2", now, NO);
  assert.deepEqual(drawnOf(u, [], past, now), { sent: [], flow: ["qy-told:h0", `qy-cmd_p2:${u}`], next: ["qy-told:o1"], strip: [] });
  forget(u);
});

test("two blocking asks answered before the hub replies to either: both in the flow, none left in Queued", () => {
  const t = "t-ahead-two-answers";
  const now = Date.now();
  const ask = (id, title) => ({ id, state: "open", blocking: true, title, thread: t, parts: [{ id: "p", required: true, spec: { kind: "text" } }] });
  const rows = { ask: { ask_a: ask("ask_a", "Ship it?"), ask_b: ask("ask_b", "Where?") }, thread: { [t]: { id: t, state: "warm", queued: [] } } };
  const answer = (id, cmd, at) => {
    const edits = predict.PREDICT["ask.answer"]({ ask: id, part: "p", value: { kind: "text", text: "yes" } }, { id: cmd, member: "mem_me", now: at, get: (k, x) => rows[k]?.[x], all: (k) => Object.entries(rows[k] ?? {}) });
    for (const e of edits) if (e.row) rows[e.kind][e.key] = e.row;
    else delete rows[e.kind][e.key];
    return rows.thread[t];
  };
  const one = answer("ask_a", "cmd_b1", now);
  assert.equal(one.state, "warm", "the premise: the other ask still blocks it");
  const both = answer("ask_b", "cmd_b2", now + 10);
  assert.deepEqual([both.state, both.queued.map((q) => q.woke)], ["running", [undefined, true]], "the premise: only the second woke it");
  assert.deepEqual(drawnOf(t, [], both, now + 20), { sent: [], flow: [`qy-cmd_b1:${t}`, `qy-cmd_b2:${t}`], next: [], strip: [] });
  // Answered a third since, the thread woken already: its turn may be taking the head, which nothing joins then.
  rows.ask.ask_c = ask("ask_c", "When?");
  const three = answer("ask_c", "cmd_b3", now + 30);
  assert.deepEqual(drawnOf(t, [], three, now + 40), { sent: [], flow: [`qy-cmd_b1:${t}`, `qy-cmd_b2:${t}`], next: [`qy-cmd_b3:${t}`], strip: [] });
  forget(t);
});

test("a member's message heading the queue, a told one behind it: the wake joins that one, both for a later turn", () => {
  const t = "t-ahead-mine-then-told";
  const now = Date.now();
  const row = answered(t, { state: "warm", queued: [mine("msg_3", "Next.", now - 500), hubs("told:h2", CHECK_IN, now - 400)] }, "cmd_m1", now, NO);
  assert.deepEqual(drawnOf(t, [], row, now), { sent: ["msg_3"], flow: [], next: ["qy-told:h2", `qy-cmd_m1:${t}`], strip: [] });
  forget(t);
});

test("a deliverable's wake is a message of its own, joined into nothing: behind the hub's told one, it waits for a later turn", () => {
  const now = Date.now();
  const whole = { ...ahead("cmd_w8", NOTES, [NOTES_HEAD], now), woke: true };
  const row = { state: "running", turn_unsaid: true, queued: [hubs("told:h3", CHECK_IN, now - 500), whole] };
  assert.deepEqual(drawnOf("t-ahead-whole", [], row, now), { sent: [], flow: ["qy-told:h3"], next: [`qy-cmd_w8:${ME}`], strip: [] });
  forget("t-ahead-whole");
  // Nor is it one a told wake after it joins.
  const told = { ...ahead("cmd_w9", ANSWERED, [ANSWER_HEAD], now), woke: true };
  const { woke: _, ...first } = whole;
  assert.deepEqual(drawnOf("t-ahead-whole-first", [], { ...row, queued: [first, told] }, now), { sent: [], flow: [`qy-cmd_w8:${ME}`], next: [`qy-cmd_w9:${ME}`], strip: [] });
  forget("t-ahead-whole-first");
});

test("a wake alone at the head is what its turn takes: drawn once, in the flow, never as the member's; a message after it is queued", () => {
  const t = "t-ahead-alone";
  const now = Date.now();
  const row = answered(t, { state: "warm", queued: [] }, "cmd_u3", now);
  const key = `cmd_u3:${t}`;
  assert.equal(turnTakes(row), key);
  assert.deepEqual(drawnOf(t, [], row, now), { sent: [], flow: [`qy-${key}`], next: [], strip: [] });
  // A message the member queues behind it waits for a later turn, as behind the hub's own.
  const more = { ...row, queued: [...row.queued, mine("msg_2", "And then?", now + 10)] };
  assert.deepEqual(drawnOf(t, [], more, now + 20), { sent: [], flow: [`qy-${key}`], next: [], strip: ["msg_2"] });
  const hub = { state: "running", turn_unsaid: true, running_since: now + 30, queued: [hubs("told:u3", HUBS_ANSWER, now + 30), more.queued[1]] };
  assert.deepEqual(drawnOf(t, [], hub, now + 40), { sent: [], flow: ["qy-told:u3"], next: [], strip: ["msg_2"] });
  // Refused instead: no ghost, and the message goes to a turn of its own.
  forget(t);
  drawnOf(t, [], row, now);
  assert.deepEqual(drawnOf(t, [], { state: "warm", queued: [] }, now + 50), { sent: [], flow: [], next: [], strip: [] });
  forget(t);
});

test("a deliverable's wake, sent by the hub just after its answer: kept a beat for it, then drawn from the hub's row", () => {
  const t = "t-ahead-notes";
  const now = Date.now();
  const local = ahead("cmd_n1", NOTES, [NOTES_HEAD], now);
  const [row] = inlinePendingFor(t, [], [local], "running", now);
  assert.equal(row.summary, "Review notes sent");
  // The answer is in, the hub's own message not yet: the row stays (no blink), the thread asleep meanwhile.
  assert.deepEqual(keys(inlinePendingFor(t, [], [], "asleep", now + 50)), [`qy-cmd_n1:${ME}`]);
  // The hub's message: its own id and words (the note's id, where it is), drawn alone.
  const hub = hubs("q_notes", `1 note on deliverable "Plan" (${D}) came from a person's review:\n1. dnt_1 at line 3 [kept] (on rev_2): Fix the intro\nPinned: {}`, now + 90);
  const out = inlinePendingFor(t, [], [hub], "asleep", now + 100);
  assert.deepEqual(keys(out), ["qy-q_notes"]);
  assert.equal(out[0].summary, "Review notes sent");
  forget(t);

  // None comes (refused, unsaid): it lets go after a beat.
  const u = "t-ahead-notes-gone";
  inlinePendingFor(u, [], [ahead("cmd_n2", NOTES, [NOTES_HEAD], now)], "running", now);
  assert.equal(inlinePendingFor(u, [], [], "asleep", now + 50).length, 1);
  assert.deepEqual(inlinePendingFor(u, [], [], "asleep", now + 10_100), []);
  forget(u);
});

test("a long batch of notes the hub cut short (`WAKE_MOST`): known by the deliverable and its first note alone", () => {
  const t = "t-ahead-notes-long";
  const now = Date.now();
  // As sync draws it: the review's head and the lowest note id only (`deliverableThings`).
  const local = ahead("cmd_n3", `3 notes on deliverable ${NOTES_HEAD}\n1. dnt_1\n2. dnt_2\n3. dnt_3`, [NOTES_HEAD, ". dnt_1 at "], now);
  inlinePendingFor(t, [], [local], "running", now);
  // The hub's, its later note lines cut (`fit_keeping_tail`): drawn alone, never the local copy beside it.
  const cut = hubs("q_long", `3 notes on deliverable "Plan" (${D}) came from a person's review:\n1. dnt_1 at line 3 [kept] (on rev_2): Fix\n2. dnt_2 at line 9 [ke…\nPinned: {}`, now + 90);
  assert.deepEqual(keys(inlinePendingFor(t, [], [cut], "asleep", now + 100)), ["qy-q_long"]);
  forget(t);
});

test("summaries: a dismissal with a note, and a deliverable's wakes, read the same drawn ahead and from the hub", () => {
  // record/src/reduce/ask.rs:3633 (`withdraw`), told under "What happened:".
  assert.equal(summarizeSystemMessage(`What happened:\n- ${DISMISSED_LINE}`), "Ask was dismissed");
  // record/src/reduce/ask.rs DISMISSED_CAME, said for a check-in archived since it asked (hub.rs `tell_ask_thread`).
  assert.equal(summarizeSystemMessage(`What happened:\n- An ask was dismissed for an earlier check-in (thr_1): ${DISMISSED_LINE}`), "Ask was dismissed");
  assert.equal(summarizeSystemMessage(`What happened:\n- ${DISMISSED_LINE}\n- Check-in: x`), "Ask was dismissed and 1 more");
  // hub/src/deliverables.rs `notes_wake_text`: from a person's review, or sent to the thread by another.
  assert.equal(summarizeSystemMessage(NOTES), "Review notes sent");
  assert.equal(summarizeSystemMessage(`3 notes on deliverable "Q3 \u201cplan\u201d" (${D}) were sent to this thread:\n1. x`), "Review notes sent");
  // `revision_wake_text`, first when the person's edits go with the notes (`fit_parts`).
  assert.equal(summarizeSystemMessage(`A person edited deliverable "Plan" (${D}): revision r1 (seq 1) \u2192 r2 (seq 2).\n${NOTES}`), "Deliverable was edited");
  assert.equal(summarizeSystemMessage(`A person accepted a proposed edit to deliverable "Plan" (${D}): revision r2 (seq 2).`), "Deliverable edit was accepted");
  // As drawn ahead of the hub, by the deliverable's id alone (the copy holds no name for it).
  assert.equal(summarizeSystemMessage(`2 notes on deliverable (${D}) came from a person's review:\n1. dnt_a\n2. dnt_b`), "Review notes sent");
  assert.equal(summarizeSystemMessage(`Notes on deliverable (${D}) came from a person's review:`), "Review notes sent");
  assert.equal(summarizeSystemMessage(`A person edited deliverable (${D}).\nNotes on deliverable (${D}) came from a person's review:`), "Deliverable was edited");
  // Hive's answer (the record's `who`).
  assert.equal(summarizeSystemMessage("What happened:\n- Hive answered your ask \u201cShip it?\u201d:\n  - p: yes"), "Ask was answered by Hive");
  // A person's own words that only read like it (no deliverable's id) are not the hub's.
  assert.equal(summarizeSystemMessage("2 notes on deliverable Plan, see above"), "System message");
  assert.equal(templateSummary("A person edited deliverable \"Plan\" yesterday"), null);
  assert.equal(templateSummary(NOTES), "Review notes sent");
  // The answer, as before.
  assert.equal(summarizeSystemMessage(ANSWERED), "Ask was answered");
  assert.equal(summarizeSystemMessage(HUBS_ANSWER), "Ask was answered");
});
