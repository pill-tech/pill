// A thread's handoff on its way to the hub (thread/handingOff.ts): what is sent meanwhile waits for the hub's word on
// it, the latest pick's where the member picked again, and is told why when the thread did not move.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const H = await load("thread/handingOff");

const held = () => {
  let settle;
  const answer = new Promise((r) => (settle = r));
  return { answer, settle };
};
/** Whether a promise has settled, a few turns of the queue on. */
const settled = async (p) => {
  let done = false;
  void p.then(() => (done = true));
  for (let i = 0; i < 8; i++) await Promise.resolve();
  return done;
};

test("nothing waits on a thread that is not being handed off", async () => {
  assert.equal(H.handingOff("t0"), false);
  assert.equal(await H.handedOff("t0"), null);
});

test("a send waits until the thread moved, and only on its own thread's handoff", async () => {
  const h = held();
  H.handOff("t1", h.answer);
  assert.equal(H.handingOff("t1"), true);
  assert.equal(H.handingOff("t2"), false);
  const sent = H.handedOff("t1");
  assert.equal(await settled(sent), false, "still on its way");
  h.settle(null);
  assert.equal(await sent, null, "moved: it goes");
  assert.equal(H.handingOff("t1"), false);
});

test("a refused handoff says why to every send that waited on it, and none after it waits", async () => {
  const h = held();
  H.handOff("t1", h.answer);
  const sent = [H.handedOff("t1"), H.handedOff("t1")];
  h.settle("Antigravity needs you to sign in");
  assert.deepEqual(await Promise.all(sent), ["Antigravity needs you to sign in", "Antigravity needs you to sign in"]);
  assert.equal(H.handingOff("t1"), false);
  assert.equal(await H.handedOff("t1"), null);
});

test("picked again before the first answered: the latest pick's answer counts", async () => {
  for (const [first, last] of [["refused", null], [null, "refused"]]) {
    const [a, b] = [held(), held()];
    H.handOff("t1", a.answer);
    const sent = H.handedOff("t1");
    H.handOff("t1", b.answer);
    a.settle(first);
    assert.equal(await settled(sent), false, "the first alone lets nothing go");
    assert.equal(H.handingOff("t1"), true);
    b.settle(last);
    assert.equal(await sent, last);
    assert.equal(H.handingOff("t1"), false);
  }
});
