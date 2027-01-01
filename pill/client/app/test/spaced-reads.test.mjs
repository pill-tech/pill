// The reads that follow a thread's calls (`thread/spacedReads.ts`): one at a time and spaced, the last asked for always
// read, and a read the hub never answers waited for no longer than `ANSWER_MOST_MS` (#105675).

import { test, beforeEach, afterEach, mock } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const S = await load("thread/spacedReads");
const turn = async () => {
  for (let i = 0; i < 4; i++) await Promise.resolve();
};

/** Reads held until the test answers them, by the order they went out. */
function held(...times) {
  const answers = [];
  const spaced = S.spacedReads(() => new Promise((ok) => answers.push(ok)), ...times);
  return { ...spaced, reads: () => answers.length, answer: async (n) => (answers[n - 1](), await turn()) };
}

const tick = async (ms) => (mock.timers.tick(ms), await turn());
beforeEach(() => mock.timers.enable({ apis: ["setTimeout"] }));
afterEach(() => mock.timers.reset());

test("a read never answered is let go of after ten seconds, and what waited behind it is read", async () => {
  assert.equal(S.ANSWER_MOST_MS, 10_000);
  const r = held();
  r.soon();
  r.soon();
  r.soon();
  await tick(9_999);
  assert.equal(r.reads(), 1, "it is waited for until then");
  await tick(1);
  assert.equal(r.reads(), 2, "then one read for all that waited");
  await r.answer(2);
  await tick(60_000);
  assert.equal(r.reads(), 2, "and nothing more");
});

test("with nothing behind it nothing is read, and the next step is read at once", async () => {
  const r = held();
  r.now();
  await tick(60_000);
  assert.equal(r.reads(), 1);
  r.soon();
  assert.equal(r.reads(), 2);
});

test("every read in a row never answered is let go of in its turn", async () => {
  const r = held();
  r.soon();
  for (let n = 2; n <= 4; n++) {
    r.soon();
    await tick(10_000);
    assert.equal(r.reads(), n);
  }
});

test("an answer in time ends the wait: the read after it has ten seconds of its own", async () => {
  const r = held();
  r.now();
  await tick(9_000);
  await r.answer(1);
  r.soon();
  r.soon();
  assert.equal(r.reads(), 2);
  await tick(9_999);
  assert.equal(r.reads(), 2, "the first read's wait never cuts it short");
  await tick(1);
  assert.equal(r.reads(), 3);
});

test("a read in place of one under way has ten seconds of its own too", async () => {
  const r = held();
  r.now();
  await tick(9_000);
  r.now();
  r.soon();
  await tick(9_999);
  assert.equal(r.reads(), 2);
  await tick(1);
  assert.equal(r.reads(), 3);
});

test("the late answer of a read let go of never ends the wait for the one after it", async () => {
  const r = held();
  r.soon();
  r.soon();
  await tick(10_000);
  r.soon();
  await r.answer(1);
  await tick(1_000);
  assert.equal(r.reads(), 2, "the second is under way still");
  await r.answer(2);
  assert.equal(r.reads(), 3);
});

test("cleared, nothing waits, not even for the read under way: a step after it is read at once", async () => {
  const r = held();
  r.soon();
  r.soon();
  r.clear();
  await tick(60_000);
  assert.equal(r.reads(), 1);
  r.soon();
  assert.equal(r.reads(), 2);
  r.soon();
  await r.answer(1);
  await tick(1_000);
  assert.equal(r.reads(), 2, "the answer from before it was cleared ends no wait");
});

test("a read that clears all as it starts leaves no wait behind it", async () => {
  let reads = 0;
  const spaced = S.spacedReads(() => (reads++, spaced.clear(), new Promise(() => {})));
  spaced.now();
  spaced.soon();
  assert.equal(reads, 2);
});

test("a read let go of unanswered is said once, before what waited is read; one answered, replaced or cleared never", async () => {
  const log = [];
  const answers = [];
  const spaced = S.spacedReads(() => (log.push("read"), new Promise((ok) => answers.push(ok))), undefined, undefined, () => log.push("late"));
  spaced.now();
  await tick(9_999);
  assert.deepEqual(log, ["read"]);
  await tick(1);
  assert.deepEqual(log, ["read", "late"], "said with nothing waiting too");
  answers[0]();
  await turn();
  await tick(60_000);
  assert.deepEqual(log, ["read", "late"], "its late answer says nothing more");

  log.length = 0;
  spaced.soon();
  spaced.soon();
  await tick(10_000);
  assert.deepEqual(log, ["read", "late", "read"]);
  answers[2]();
  await turn();
  await tick(60_000);
  assert.deepEqual(log, ["read", "late", "read"], "answered in time");

  log.length = 0;
  spaced.now();
  await tick(5_000);
  spaced.now();
  await tick(9_999);
  assert.deepEqual(log, ["read", "read"], "the one replaced is not said");
  spaced.clear();
  await tick(60_000);
  assert.deepEqual(log, ["read", "read"], "nor one cleared");
});

test("the gap and the longest wait are the caller's to set", async () => {
  const r = held(50, 200);
  r.soon();
  r.soon();
  await tick(199);
  assert.equal(r.reads(), 1);
  await tick(1);
  assert.equal(r.reads(), 2);
  await r.answer(2);
  r.soon();
  await tick(49);
  assert.equal(r.reads(), 2);
  await tick(1);
  assert.equal(r.reads(), 3);
});
