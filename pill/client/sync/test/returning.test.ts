// What a screen is told of the line and the copy when it is not a first catch-up from nothing: a line dropped mid
// catch-up keeps what came, a page opened again over it is no device just paired, a reconnect is said as one until
// the hub welcomes it, a `behind` is history, a save that fails is tried again, a fill refused is let go.

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";

import { IdbDisk, NoDisk } from "../src/disk.js";
import type { Delta } from "../src/disk.js";
import { Engine } from "../src/engine.js";
import type { HubFrame } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import type { Status, SyncProgress, ToPage } from "../src/protocol.js";
import { StandIn, until } from "./hub.js";
import { sleep } from "./util.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000, saveEvery: 30, locks: null };
const SIZE = { wire: 0, json: 0, heard: 0, readMs: 0 };

/** Hands the engine a frame as if the line read it. */
function feed(engine: Engine, frame: HubFrame) {
  (engine as unknown as { frame: (f: HubFrame, size: typeof SIZE) => void }).frame(frame, SIZE);
}

/** Calls `at(part)` as each part of a catch-up is whole, after the copy takes it. */
function onPart(engine: Engine, at: (part: string) => void) {
  const caughtUp = engine.copy.caughtUp.bind(engine.copy);
  engine.copy.caughtUp = (rev, part) => {
    const applied = caughtUp(rev, part);
    at(part ?? "all");
    return applied;
  };
}

test("a line dropped mid catch-up saves what came; the page opened again draws it, and is no device just paired", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 5_000, items: 100, outcomes: 10, asks: 20 });
    // A project on screen, so its discussions come with the first part.
    const project = world.projects[0] as string;
    const first = await startLocal({ url: hub.url, token: hub.token, project, disk: new IdbDisk("cut-short"), offline: true, ...quick });
    let rows = 0;
    onPart(first.engine, (part) => {
      // The first screen came; the line drops before the rest.
      if (part === "first") {
        rows = first.engine.copy.size();
        first.engine.line.stop("cut short for the test");
      }
    });
    first.engine.handle({ op: "online" });
    await until(() => rows > 0 && first.engine.line.state === "stopped", 30_000, "the first part, then the drop");
    assert.equal(first.engine.caughtUp, false);
    assert.equal(first.pill.status.sync?.initial, true);
    await sleep(100);
    await first.close();

    const again = await startLocal({ url: hub.url, token: hub.token, project, disk: new IdbDisk("cut-short"), offline: true, ...quick });
    try {
      assert.ok(again.engine.copy.size() >= rows, `${again.engine.copy.size()} rows read back of ${rows}`);
      assert.ok(again.engine.copy.have.core > 0, "core was saved whole");
      assert.equal(again.engine.copy.have.threads, 0, "the thread index was not whole: it says so");
      assert.ok(again.engine.copy.kind("thread").size > 0, "the first screen's threads were saved");
      assert.equal(again.pill.status.sync?.initial, false, "a page with a first screen to draw is not covered as a device just paired");
    } finally {
      await again.close();
    }
  } finally {
    await hub.stop();
  }
});

test("a reconnect after the first part: initial until caught up, and reconnecting (never ready) until the hub welcomes the new line", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 5_000, items: 100, outcomes: 10, asks: 20 });
    const project = world.projects[0] as string;
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, project, offline: true, ...quick });
    try {
      const seen: Array<{ line: string; first: boolean; sync: SyncProgress }> = [];
      const unwatch = pill.onStatus((s: Status) => s.sync && seen.push({ line: s.line, first: s.first, sync: s.sync }));
      let restarted = false;
      onPart(engine, (part) => {
        if (part === "first" && !restarted) {
          restarted = true;
          engine.line.restart("dropped for the test");
        }
      });
      engine.handle({ op: "online" });
      await pill.until((s) => s.caughtUp);
      await sleep(50);
      unwatch();
      assert.ok(restarted, "the first part came");
      // From the first status that says the first part is whole: the line drops right then (statuses reach the page
      // in their order, after the engine has moved on).
      const whole = seen.findIndex((s) => s.first);
      assert.ok(whole >= 0, "the first part was said whole");
      const after = seen.slice(whole);
      const ready = after.findIndex((s) => s.sync.phase === "ready");
      assert.ok(ready > 0, "never ready again");
      const reconnecting = after.findIndex((s) => s.line === "open" && s.sync.phase === "reconnecting");
      assert.ok(reconnecting >= 0 && reconnecting < ready, "between open and welcome it was not said to be reconnecting");
      assert.ok(after.slice(0, ready).some((s) => !s.first && s.sync.initial), "first dropped on the new line, still initial");
      assert.ok(after.slice(0, ready).every((s) => s.sync.initial), "initial until the first catch-up ended");
      assert.ok(after.slice(ready).every((s) => !s.sync.initial));
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a `behind` on a caught-up line is history: caught up still, catching again", async () => {
  const hub = await StandIn.start();
  try {
    await hub.ask("world", { threads: 200, items: 20, outcomes: 5, asks: 5 });
    const { pill, engine, close } = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await pill.until((s) => s.caughtUp && s.sync?.phase === "ready");
      feed(engine, { t: "behind", from: engine.copy.rev } as HubFrame);
      const s = await pill.until((s) => s.sync?.phase !== "ready");
      assert.equal(s.sync?.phase, "history");
      assert.equal(s.caughtUp, true);
      assert.equal(s.sync?.initial, false);
      assert.ok(s.sync!.startedAt !== null && Date.now() - s.sync!.startedAt < 5_000, "a fresh start time");
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
  }
});

test("a device that held a copy is never initial, though the hub sends every collection whole", async () => {
  const hub = await StandIn.start();
  try {
    await hub.ask("world", { threads: 3_000, items: 100, outcomes: 10, asks: 20 });
    const first = await startLocal({ url: hub.url, token: hub.token, disk: new IdbDisk("returning"), ...quick });
    await first.pill.until((s) => s.caughtUp);
    await first.close();
    // Another record, far younger: the copy is ahead of it, and is sent everything whole.
    await hub.ask("world", { threads: 100, items: 10, outcomes: 2, asks: 2 });
    const again = await startLocal({ url: hub.url, token: hub.token, disk: new IdbDisk("returning"), offline: true, ...quick });
    try {
      const seen: SyncProgress[] = [];
      const unwatch = again.pill.onStatus((s) => s.sync && seen.push(s.sync));
      again.engine.handle({ op: "online" });
      await again.pill.until((s) => s.caughtUp);
      unwatch();
      assert.ok(again.engine.copy.resets > 0, "nothing was sent whole");
      assert.ok(seen.length > 0 && seen.every((s) => !s.initial), "a returning device was said to be initial");
    } finally {
      await again.close();
    }
  } finally {
    await hub.stop();
  }
});

test("a save that fails is tried again, after longer each time, and stops once one succeeds", async () => {
  let fails = 2;
  const tries: number[] = [];
  class Flaky extends NoDisk {
    override async save(_delta?: Delta) {
      tries.push(performance.now());
      if (fails-- > 0) throw new Error("the database closed");
    }
  }
  const engine = new Engine({ url: "ws://127.0.0.1:9/", token: "t", offline: true, locks: null, disk: new Flaky(), saveRetryEvery: 40, post: () => {} });
  await engine.start();
  (engine as unknown as { saveWhole: boolean }).saveWhole = true;
  await engine.saveNow();
  await until(() => tries.length === 3, 2_000, "two tries after the first");
  await sleep(400);
  assert.equal(tries.length, 3, "tried again after a save succeeded");
  // 40 ms, then 120 ms.
  assert.ok(tries[1]! - tries[0]! >= 35, `${tries[1]! - tries[0]!} ms`);
  assert.ok(tries[2]! - tries[1]! >= 110, `${tries[2]! - tries[1]!} ms`);

  // Failing for good: three tries after the first, then none.
  fails = 100;
  tries.length = 0;
  (engine as unknown as { saveWhole: boolean }).saveWhole = true;
  await engine.saveNow();
  await until(() => tries.length === 4, 5_000, "three tries after the first");
  await sleep(1_200);
  assert.equal(tries.length, 4);
  engine.stop();
});

test("a fill the hub refuses is let go: its rows may be asked for again, and the line is idle", async () => {
  const posted: ToPage[] = [];
  const engine = new Engine({ url: "ws://127.0.0.1:9/", token: "t", offline: true, locks: null, post: (m) => posted.push(m) });
  await engine.start();
  const e = engine as unknown as { filling: Map<number, string[]>; asked: Set<string>; idle: () => boolean };
  engine.caughtUp = true;
  e.filling.set(41, ["thr_a", "thr_b"]);
  e.asked.add("thr_a").add("thr_b");
  assert.equal(e.idle(), false);
  feed(engine, { t: "failed", req: 41, reason: "too many reads are waiting" } as HubFrame);
  assert.equal(e.filling.size, 0);
  assert.equal(e.asked.size, 0);
  assert.equal(e.idle(), true);
  engine.stop();
});
