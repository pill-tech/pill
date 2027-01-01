// A capsule picked while the ring goes round by itself is the one it stops on, the one in front as well: that one was
// left to go by, and the next to come to the front took its place. The ring alone (`craft/ring.ts`), with no page; as
// the app has it on screen, in capsule-pick-browser.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const { Ring, RING } = await load("craft/ring", { "../appearance/motion": "const lessMotion = () => globalThis.__lessMotion === true;" });

/** Left alone it goes round for this long (s), slower from the ninth on. */
const ROUND = 14;
/** `secs` on, a frame at a time; whether it still moves. */
function play(ring, secs) {
  let moving = true;
  for (let i = 0; i < Math.round(secs * 60); i++) ({ moving } = ring.play(1 / 60));
  return moving;
}
/** A ring that has gone round for `secs`, and what it says comes to the front from then on. */
function turning(secs) {
  const ring = new Ring();
  play(ring, secs);
  const told = [];
  ring.onPick = (f) => told.push(f.id);
  return { ring, told };
}
/** It lies still, `id` square to the front. */
function restsOn(ring, id, at) {
  assert.equal(play(ring, ROUND + 4), false, `${at}: it is still`);
  assert.equal(ring.finish.id, id, at);
  assert.equal(ring.angle.x, ring.angle.to, `${at}: square to the front`);
}

test("the one in front, picked at any point of the turn: the ring stops on it, and no other comes to the front", () => {
  const seen = new Set();
  for (let tenths = 1; tenths < ROUND * 10; tenths++) {
    const secs = tenths / 10;
    const { ring, told } = turning(secs);
    const { id } = ring.finish;
    const at = `${id} at ${secs.toFixed(1)} s`;
    seen.add(id);
    assert.equal(ring.pick(id), true, at);
    restsOn(ring, id, at);
    assert.deepEqual(told, [], at);
  }
  assert.ok(seen.size > 3, `several came by: ${[...seen]}`);
});

test("with less motion, the one in front, picked: it is square to the front at once, and stays when motion is back", (t) => {
  t.after(() => delete globalThis.__lessMotion);
  // 0: less motion from the start. Later: asked for as the ring goes round, which stops it where it is.
  for (let tenths = 0; tenths < ROUND * 10; tenths++) {
    const secs = tenths / 10;
    globalThis.__lessMotion = tenths === 0;
    const { ring, told } = turning(secs);
    globalThis.__lessMotion = true;
    play(ring, 3);
    told.length = 0;
    const { id } = ring.finish;
    const at = `${id} at ${secs.toFixed(1)} s`;
    assert.notEqual(ring.angle.x, Math.round(ring.angle.x / (Math.PI / 4)) * (Math.PI / 4), `${at}: not square before`);
    assert.equal(ring.pick(id), true, at);
    const { x } = ring.angle;
    const { moving, cut } = ring.play(1 / 60);
    assert.deepEqual([moving, cut], [false, true], `${at}: it is still, and another picture`);
    assert.equal(ring.play(1 / 60).cut, false, `${at}: told once`);
    assert.deepEqual([ring.angle.x, ring.angle.to, ring.angle.v], [x, x, 0], `${at}: there at once`);
    assert.equal(ring.pick(id), false, `${at}: the same pick again changes nothing`);

    globalThis.__lessMotion = false;
    restsOn(ring, id, at);
    assert.equal(ring.angle.x, x, `${at}: it does not go round again`);
    assert.deepEqual(told, [], at);
  }
});

test("any other, picked as it turns, is brought to the front past none", () => {
  for (const { id } of RING) {
    const { ring, told } = turning(3);
    if (id === ring.finish.id) continue;
    assert.equal(ring.pick(id), true, id);
    restsOn(ring, id, id);
    assert.deepEqual(told, [id]);
  }
});

test("the one in front, picked where the ring does not go round by itself: nothing changes", () => {
  const still = new Ring("cobalt");
  play(still, 3);
  assert.equal(still.pick("cobalt"), false);
  restsOn(still, "cobalt", "at rest");

  // A proposal card hands back the one the member just brought in (asks/CapsuleHead.tsx), still on its way.
  const coming = new Ring("cobalt");
  play(coming, 3);
  coming.step(1);
  play(coming, 0.1);
  const { id } = coming.finish;
  const [x, v, to] = [coming.angle.x, coming.angle.v, coming.angle.to];
  assert.notEqual(x, to, "on its way");
  assert.equal(coming.pick(id), false);
  assert.deepEqual([coming.angle.x, coming.angle.v, coming.angle.to], [x, v, to]);
  restsOn(coming, id, "on its way");
});

test("none is picked out of the hand that holds the ring", () => {
  const { ring } = turning(3);
  ring.grab();
  const { angle: { to }, finish: { id } } = ring;
  for (const f of RING) assert.equal(ring.pick(f.id), false, f.id);
  assert.deepEqual([ring.held, ring.angle.to, ring.finish.id], [true, to, id]);
});
