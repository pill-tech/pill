// A thread waiting in the queue while its node runs a turn of its own (B46, `thread/ranAhead.ts`): the turn's live end
// stays drawn and Stop asks `thread.interrupt`. A thread that only waits draws the wait, whose Cancel wait asks
// `queue.cancel`, and no Stop. A running thread is as before. Whether a turn is open is read from the version that
// runs, whichever version the reader has open. A Stop pressed on a turn run ahead is held against that turn's start
// mark: the thread going warm, or queued again under a follow-up's turn, keeps it stopping until the node's end comes.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const { openTurn, openTurnStart, liveEndOf } = await load("thread/ranAhead");
const { runsNow } = await load("shell/grouping");
const { requestStop, isStopping, settleStop, RETRY_MS } = await load("thread/stopping");
const { shows, currentVersion } = await load("../../sync/src/versions");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const settle = () => new Promise((r) => setTimeout(r, 0));

const started = (seq) => ({ seq, at: seq, turn: { mark: "started" } });
const ended = (seq) => ({ seq, at: seq, turn: { mark: "ended", outcome: "completed" } });
const said = (seq) => ({ seq, at: seq, entry: { kind: "text", text: "Working on it" } });
const message = (seq) => ({ seq, at: seq, entry: { kind: "message", text: "One more thing" } });
const retracted = (piece) => ({ ...piece, retract: true });

/** What the live end draws for a row and its transcript, as the thread pane reads it. */
const kindOf = (row, pieces) => liveEndOf(row, !!row && runsNow(row), row?.state === "queued" && openTurn(pieces));

/** The pieces one version shows, as the pane filters them (`Thread.tsx`). */
const ofVersion = (pieces, vs, n) => (vs.length > 0 ? pieces.filter((p) => shows(vs, n, p.seq)) : pieces);

test("a turn is open from its start mark until its end mark", () => {
  assert.equal(openTurn([]), false, "nothing read");
  assert.equal(openTurn([said(1), said(2)]), false, "a window that begins mid-turn says nothing of one");
  assert.equal(openTurn([started(1)]), true, "a start mark alone");
  assert.equal(openTurn([started(1), said(2), message(3)]), true, "a message mid-turn leaves it open");
  assert.equal(openTurn([started(1), said(2), ended(3)]), false, "started then ended");
  assert.equal(openTurn([started(1), ended(2), message(3)]), false, "a message after the end opens nothing");
  assert.equal(openTurn([started(1), ended(2), started(3), said(4)]), true, "the newest turn is the one read");
  assert.equal(openTurn([started(1), said(2), ended(3), started(4), ended(5)]), false, "the newest turn ended");
  assert.equal(openTurn([started(1), said(2), retracted(ended(3))]), true, "a retracted end mark is not read");
  assert.equal(openTurn([started(1), ended(2), retracted(started(3)), said(4)]), false, "a retracted start mark is not read");
});

test("the open turn's start mark: its seq while open, null once ended or with no mark", () => {
  assert.equal(openTurnStart([]), null, "nothing read");
  assert.equal(openTurnStart([said(1), said(2)]), null, "a window that begins mid-turn, no start in it");
  assert.equal(openTurnStart([started(1)]), 1);
  assert.equal(openTurnStart([started(3), said(4), message(5)]), 3, "the start's seq, whatever follows it");
  assert.equal(openTurnStart([started(1), said(2), ended(3)]), null, "ended");
  assert.equal(openTurnStart([started(1), ended(2), started(5), said(6)]), 5, "the newest start wins");
  assert.equal(openTurnStart([started(1), said(2), retracted(ended(3))]), 1, "a retracted end mark is not read");
  assert.equal(openTurnStart([started(1), ended(2), retracted(started(3)), said(4)]), null, "a retracted start mark is not read");
  assert.equal(openTurnStart([started(1), retracted(started(3)), said(4)]), 1, "past a retracted start, the one before it");
});

test("queued with a turn open on its node: live, with Stop; queued alone: the wait; running: as before", () => {
  const queued = { id: "thr_q", state: "queued", turn: "trn_1" };
  const running = { id: "thr_r", state: "running", turn: "trn_1" };
  const idle = { id: "thr_i", state: "idle" };
  const warm = { id: "thr_w", state: "warm", turn: null };
  const open = [started(1), said(2)];
  const over = [started(1), said(2), ended(3)];

  assert.equal(kindOf(queued, open), "ahead", "ran ahead of the queue: its turn streams");
  assert.equal(kindOf(queued, over), "waiting", "its turn ended while it still waits: the wait again");
  assert.equal(kindOf(queued, []), "waiting", "a genuine wait, nothing open");
  assert.equal(kindOf(running, open), "running");
  assert.equal(kindOf(running, over), "running", "the record's turn runs, whatever the window holds");
  assert.equal(kindOf(idle, over), "idle");
  assert.equal(kindOf(idle, open), "idle", "only a queued row runs ahead");
  assert.equal(kindOf(warm, open), "idle", "only a queued row runs ahead");
  assert.equal(kindOf(warm, over), "idle");
  assert.equal(kindOf(undefined, open), "idle", "no row yet");
  assert.equal(liveEndOf(undefined, true, true), "idle", "no row: nothing drawn, whatever else is said");
});

test("whether a turn is open is read from the version that runs, not the one the reader opened", () => {
  // Version 1 ran a turn and ended it; the member's message (seq 5) was edited into version 2, whose turn the node
  // runs ahead of the queue.
  const vs = [
    { n: 1, parent: 0, from: 0, until: 9 },
    { n: 2, parent: 1, edited: 5, from: 10 },
  ];
  const pieces = [started(1), said(2), ended(3), message(5), started(6), said(7), ended(8), started(10), said(11)];
  const current = currentVersion(vs);
  assert.equal(current, 2);
  assert.equal(openTurn(ofVersion(pieces, vs, 1)), false, "the older version, as opened, holds no open turn");
  assert.equal(openTurn(ofVersion(pieces, vs, current)), true, "the version that runs has its turn open");
  const queued = { id: "thr_v", state: "queued", turn: "trn_2", versions: vs };
  assert.equal(kindOf(queued, ofVersion(pieces, vs, current)), "ahead", "Stop stays while an older version is opened");

  // Version 1's last turn was left without an end; version 2 waits for its slot with no piece of its own yet.
  const left = [
    { n: 1, parent: 0, from: 0, until: null },
    { n: 2, parent: 1, edited: 5, from: null },
  ];
  const abandoned = [started(1), said(2), ended(3), message(5), started(6), said(7)];
  assert.equal(openTurn(abandoned), true, "unfiltered, the abandoned turn would read as open");
  assert.equal(openTurn(ofVersion(abandoned, left, currentVersion(left))), false, "the version that runs has none open");
  assert.equal(kindOf({ ...queued, versions: left }, ofVersion(abandoned, left, currentVersion(left))), "waiting");
});

/** A `send` that records what it was asked and answers as told. */
function sender(answer = () => Promise.resolve({ ok: true })) {
  const calls = [];
  const fn = (name, args) => (calls.push([name, args]), { answer: answer() });
  return { calls, fn };
}

/**
 * The pane's state for a row and its transcript (`Thread.tsx`): `openSeq` the open turn's start mark, `stopping` and
 * `live` as the pane reads them. `openSeq` passed as `undefined`: the window still loading.
 */
const pane = (thread, row, openSeq) => {
  const running = !!row && runsNow(row);
  const turn = (row && row.turn) || null;
  const kind = liveEndOf(row, running, row?.state === "queued" && openSeq !== null && openSeq !== undefined);
  const stopping = isStopping(thread, running, turn, openSeq);
  return { running, turn, kind, stopping, live: running || kind === "ahead" || stopping };
};
/** The pane's settle effect, as it runs on each change. */
const settleAs = (thread, row, openSeq) => settleStop(thread, !!row && runsNow(row), (row && row.turn) || null, openSeq);

test("Stop on a turn run ahead asks thread.interrupt, and rests until it ends or the thread runs", async () => {
  const { calls, fn } = sender();
  const thread = "thr_ahead";
  const queued = { id: thread, state: "queued", turn: "trn_1" };

  assert.equal(pane(thread, queued, 1).live, true);
  assert.equal(pane(thread, queued, 1).kind, "ahead");
  assert.equal(requestStop(thread, "trn_1", fn, undefined, 1), true);
  assert.deepEqual(calls, [["thread.interrupt", { thread }]], "never queue.cancel");
  assert.equal(pane(thread, queued, 1).stopping, true, "marked at once");
  await settle();
  assert.equal(pane(thread, queued, 1).stopping, true, "the Stop rests while it is on its way");

  // Admitted meanwhile, as the turn its node runs: the same turn, still stopping, even once its start scrolls out.
  const admitted = { ...queued, state: "running" };
  settleAs(thread, admitted, 1);
  assert.equal(pane(thread, admitted, 1).stopping, true, "kept across admission");
  settleAs(thread, admitted, null);
  assert.equal(pane(thread, admitted, null).stopping, true, "kept with its start mark out of the window");

  // Its end comes while the thread waits again: the mark goes, and the wait is drawn again.
  settleAs(thread, queued, null);
  assert.equal(pane(thread, queued, null).stopping, false);
  assert.equal(pane(thread, queued, null).kind, "waiting");
  assert.equal(calls.length, 1, "nothing else was asked");
});

test("Stop on a turn run ahead holds while the hub requeues a follow-up under a new turn, until the end lands", async () => {
  const { calls, fn } = sender();
  const thread = "thr_ahead_follow";
  const queuedX = { id: thread, state: "queued", turn: "trn_X" };
  assert.equal(requestStop(thread, "trn_X", fn, undefined, 1), true);
  await settle();

  // The hub drops the queue entry at once (warm, no turn) while the node's end has not come.
  const warm = { id: thread, state: "warm", turn: null };
  settleAs(thread, warm, 1);
  assert.equal(pane(thread, warm, 1).stopping, true, "still stopping, warm");
  assert.equal(pane(thread, warm, 1).live, true, "the live end stays");

  // after_turn queues the follow-up under a new turn while the stopped one is still open.
  const queuedY = { id: thread, state: "queued", turn: "trn_Y" };
  settleAs(thread, queuedY, 1);
  assert.equal(pane(thread, queuedY, 1).stopping, true, "still stopping, queued again under trn_Y");
  assert.equal(pane(thread, queuedY, 1).live, true);
  assert.equal(requestStop(thread, "trn_Y", fn, undefined, 1), false, "a second press asks nothing");
  assert.deepEqual(calls, [["thread.interrupt", { thread }]], "no second interrupt: the follow-up keeps its place");

  // The node's end lands: the mark goes and the follow-up's wait is drawn.
  settleAs(thread, queuedY, null);
  assert.equal(pane(thread, queuedY, null).stopping, false);
  assert.equal(pane(thread, queuedY, null).kind, "waiting");
});

test("Stop on a turn run ahead with nothing to follow stays live while warm, until the end lands", async () => {
  const { calls, fn } = sender();
  const thread = "thr_ahead_warm";
  const queued = { id: thread, state: "queued", turn: "trn_7" };
  assert.equal(requestStop(thread, "trn_7", fn, undefined, 1), true);
  assert.deepEqual(calls, [["thread.interrupt", { thread }]]);
  await settle();
  assert.equal(pane(thread, queued, 1).stopping, true);

  const warm = { id: thread, state: "warm", turn: null };
  settleAs(thread, warm, 1);
  assert.equal(pane(thread, warm, 1).stopping, true, "warm, the end not come: still stopping");
  assert.equal(pane(thread, warm, 1).live, true, "the live end stays while its turn is open");

  settleAs(thread, warm, null);
  assert.equal(pane(thread, warm, null).stopping, false, "the mark is gone once the end lands");
  assert.equal(pane(thread, warm, null).live, false);
  assert.equal(pane(thread, warm, null).kind, "idle");
});

test("a Stop on a turn run ahead goes once another turn runs or starts", async () => {
  const never = () => ({ answer: new Promise(() => {}) });

  // Stopped, then another turn admitted while the old start was never closed in the window.
  const t1 = "thr_ahead_other_run";
  requestStop(t1, "trn_X", never, undefined, 1);
  const runningY = { id: t1, state: "running", turn: "trn_Y" };
  assert.equal(pane(t1, runningY, 1).stopping, false, "another admitted turn is not stopping");
  settleAs(t1, runningY, 1);
  assert.equal(pane(t1, { id: t1, state: "queued", turn: "trn_X" }, 1).stopping, false, "the mark is gone");
  assert.equal(requestStop(t1, "trn_Y", never), true, "the new turn can be stopped");
  settleAs(t1, { id: t1, state: "warm", turn: null }, null);

  // A new start mark without an end: another turn runs ahead.
  const t2 = "thr_ahead_other_start";
  requestStop(t2, "trn_X", never, undefined, 1);
  const queued = { id: t2, state: "queued", turn: "trn_X" };
  assert.equal(pane(t2, queued, 5).stopping, false, "a newer turn run ahead is not stopping");
  settleAs(t2, queued, 5);
  assert.equal(pane(t2, queued, 1).stopping, false, "the mark is gone");
  assert.equal(requestStop(t2, "trn_X", never, undefined, 5), true, "the newer turn can be stopped");
  settleAs(t2, queued, null);
});

test("a Stop on a turn run ahead outlives a window still loading, not a settled thread, nor its retry time", async () => {
  const never = () => ({ answer: new Promise(() => {}) });
  const thread = "thr_ahead_loading";
  const warm = { id: thread, state: "warm", turn: null };
  requestStop(thread, "trn_X", never, undefined, 1);
  settleAs(thread, warm, undefined);
  assert.equal(pane(thread, warm, 1).stopping, true, "a window still loading ends nothing");
  // Settled (archived): the pane passes null, which lets it go.
  settleAs(thread, { id: thread, state: "archived", turn: null }, null);
  assert.equal(pane(thread, warm, 1).stopping, false, "settled: gone");

  // Still on its way after a while: Stop can be pressed again.
  assert.equal(typeof RETRY_MS, "number");
  assert.equal(requestStop(thread, "trn_X", never, 5, 1), true);
  assert.equal(pane(thread, warm, 1).stopping, true);
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(pane(thread, warm, 1).stopping, false, "its retry time is up");
  assert.equal(requestStop(thread, "trn_X", never, 5, 1), true, "pressed again");
  await new Promise((r) => setTimeout(r, 20));
});

test("the pane draws the wait only with nothing open, and the composer's Stop stands for a turn run ahead", () => {
  const thread = source("thread/Thread.tsx");
  // Open or not is read from the version that runs (`current()`); what is drawn stays the version opened.
  assert.match(thread, /const currentPieces = createMemo\(\(\) => \{[\s\S]*?pieces\.filter\(\(p\) => shows\(vs, current\(\), p\.seq\)\)/);
  assert.match(thread, /const version = \(\) => picked\(\) \?\? current\(\);/);
  // The transcript is read in its own memo (`readTurns`); the background and discussion lines are laid over it apart.
  assert.match(thread, /const readTurns = createMemo<Turn\[\]>\(\(was\) => \{[\s\S]*?const n = version\(\);[\s\S]*?shows\(vs, n, p\.seq\)/);
  // Wave S3b: a working set pairs discussion lines only once every discussion is known (`whole`).
  assert.match(thread, /const laidTurns = createMemo<Turn\[\]>\(\(was\) => keepTurns\(was, withDiscussions\(withBackground\(readTurns\(\), jobs\(\)\), started\(\)(, \{ whole: !workingSetActive\(\)( \|\| originComplete\(\))? \})?\)\)\);/);
  // The live end: the wait only when the thread waits with nothing open; else Live, running while a turn streams.
  assert.match(thread, /const openSeq = createMemo\(\(\) => openTurnStart\(currentPieces\(\)\)\);/);
  assert.match(thread, /liveEndOf\(row\(\), running\(\), queued\(\) && openSeq\(\) !== null\)/);
  // Else the live end's own line (a question for the member, Stuck, a question to another thread: `ownLine`); else Live,
  // unless the thread waits on its background group, which its group's line alone says (`trayWaits`);
  // a command of its own running beside a sub-agent keeps its live line even then (`runsBeside`), and a message just sent
  // says what it waits on there, with no turn running (`sentSays`), under the sender drawn for its reply (`senderAhead`).
  assert.match(thread, /<Show when=\{liveEndKind\(\) === "waiting"\} fallback=\{\s*<Show when=\{ownLine\(\)\} fallback=\{<Show when=\{!trayWaits\(\) \|\| runsBeside\(\) \|\| sentSays\(\) \|\| senderAhead\(\)\}><Live turn=\{liveAg\(\)\} running=\{live\(\)\}/);
  // The live end's turn is the running version's: the opened one's turns when it is that version, else read anew.
  // Read as the transcript is: a channel's or a contact's thread keeps its old messages the member's (#41155).
  assert.match(thread, /const liveAg = createMemo\(\(\) => \{\s*const ts = picked\(\) === null \|\| picked\(\) === current\(\) \? turns\(\) : read\(currentPieces\(\), props\.id, \{ legacyChannel: legacyChannel\(\) \}\);/);
  assert.match(thread, /read\(vs\.length \? pieces\.filter\(\(p\) => shows\(vs, n, p\.seq\)\) : pieces, props\.id, \{ legacyChannel: legacyChannel\(\) \}\)/, "the opened version reads the same way");
  assert.doesNotMatch(thread, /<Show when=\{queued\(\)\} fallback=\{<Live/, "never the wait for a queued thread whose turn streams");
  // Stop, from the live line or the composer, is `requestStop`, marked against the turn that streams.
  assert.match(thread, /const ranAhead = \(\) => liveEndKind\(\) === "ahead";/);
  assert.match(thread, /const live = \(\) => running\(\) \|\| ranAhead\(\) \|\| stopping\(\) \|\| sentBegun\(\);/);
  assert.match(thread, /const activeOpenSeq = \(\) => \(settled\(\) \? null : openSeq\(\)\);/);
  assert.match(thread, /return !w \|\| w\.loading \? undefined : openSeq\(\);/, "a window still loading ends no turn");
  assert.match(thread, /const stopping = \(\) => isStopping\(props\.id, running\(\), turnId\(\), activeOpenSeq\(\)\);/);
  assert.match(thread, /const stop = \(\) => void requestStop\(props\.id, turnId\(\), send, undefined, ranAhead\(\) \? openSeq\(\) : null\);/);
  assert.match(thread, /\[props\.id, running\(\), turnId\(\), settledOpenSeq\(\)\] as const/);
  assert.match(thread, /settleStop\(state\[0\], state\[1\], state\[2\], state\[3\]\)/);
  // The composer still steers only a turn the record runs; it is told of one run ahead, and its start, beside that.
  assert.match(thread, /running=\{running\(\)\}\s*ranAhead=\{ranAhead\(\)\}\s*openSeq=\{activeOpenSeq\(\)\}/);
  // The desk still says why the thread waits.
  assert.match(thread, /queued\(\) \? slotWait\(\)\.reason : ""/);

  const composer = source("thread/Composer.tsx");
  assert.match(composer, /ranAhead\?: boolean;/);
  assert.match(composer, /openSeq\?: number \| null;/);
  // Queue only for a turn the record runs (a steer); Stop for that one or one run ahead, wired to `requestStop`.
  // A pick staged for another harness makes Send itself queue (NH-4): the second Queue goes then, as it does while a queued
  // message is edited (Save). Stop lets a send's own second tap go by, never a press of its own.
  assert.match(composer, /<Show when=\{steers\(\) && !queuesInstead\(\) && !editing\(\)\}>\s*<button[^\n]*onClick=\{\(\) => submit\("queue"\)\}>\s*\{t\("composer\.box\.queue"\)\}\s*<\/button>\s*<\/Show>/);
  assert.match(
    composer,
    /<Show when=\{steers\(\) \|\| !!props\.ranAhead \|\| stopping\(\)\}>\s*<button[\s\S]*?aria-label=\{t\(stopping\(\) \? "composer\.box\.stopping" : "composer\.box\.stop"\)\}\s*disabled=\{stopping\(\)\}\s*aria-busy=\{stopping\(\) \? "true" : undefined\}\s*onPointerDown=\{\(e\) => \(stopDownAt = e\.timeStamp\)\}\s*onPointerCancel=\{\(\) => \(stopDownAt = null\)\}\s*onClick=\{\(e\) => \{\s*const made = e\.detail > 0 \? \(stopDownAt \?\? e\.timeStamp\) : e\.timeStamp;\s*stopDownAt = null;\s*if \(props\.thread && made - pressedAt > STOP_AFTER_SEND_MS\) requestStop\(props\.thread, turnId\(\), send, undefined, props\.ranAhead \? \(props\.openSeq \?\? null\) : null\);\s*\}\}/,
  );
  assert.match(composer, /isStopping\(props\.thread, !!props\.running, turnId\(\), props\.openSeq\)/);

  // Cancel wait stays the queue's: `queue.cancel`, never an interrupt.
  const wait = source("thread/SlotWait.tsx");
  assert.match(wait, /send\("queue\.cancel"/);
  assert.doesNotMatch(wait, /thread\.interrupt/);
  assert.match(source("thread/stopping.ts"), /sendFn\("thread\.interrupt", \{ thread \}\)/);
});
