// A device whose access is taken away: its open line is cut at once with
// the reason, the client shows it signed out, forgets everything it held
// (in memory and on the device), dials no more, and sends nothing it held
// again. A device revoked while it was away is told so at its hello.

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";

import { IdbDisk } from "../src/disk.js";
import type { Locks } from "../src/engine.js";
import { startLocal } from "../src/local.js";
import { LISTS } from "../src/lists.js";
import { StandIn, until } from "./hub.js";
import { assertEqualsRecord, sleep } from "./util.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000, saveEvery: 30 };

test("a device revoked while its line is open is cut off at once, shows it signed out, and forgets what it held", async () => {
  const hub = await StandIn.start();
  try {
    const project = (await hub.ask("project", { name: "A launch" })).id as string;
    const thread = (await hub.ask("thread", { project, title: "A thread" })).id as string;
    await hub.ask("say", { thread, count: 40, per_block: 10 });
    await hub.ask("pair", { token: "phone" });
    const phone = await startLocal({ url: hub.url, token: "phone", disk: new IdbDisk("revoked-phone"), ...quick });
    const desk = await startLocal({ url: hub.url, token: hub.token, ...quick });
    try {
      await assertEqualsRecord(hub, phone.engine);
      const list: string[][] = [];
      phone.pill.watchList(LISTS.discussions(project), (keys) => list.push(keys));
      const watch = phone.pill.watchThread(thread, () => {});
      await until(() => phone.pill.thread(thread)?.last === 40);
      await sleep(100); // saved

      // The device is revoked with its line open.
      const dialled = (await hub.ask("stats")).dialled as number;
      const revoked = await hub.ask("revoke", { token: "phone", reason: "the device was signed out" });
      assert.equal(revoked.cut, 1);
      await until(() => phone.pill.status.signedOut !== undefined, 3_000, "the phone shown signed out");
      assert.equal(phone.pill.status.line, "stopped");
      assert.equal(phone.pill.status.why, "the device was signed out");
      // A command made now is refused here and never sent.
      const sent = phone.pill.send("thread.rename", { thread, title: "From a revoked phone" });
      const answer = await sent.answer;
      assert.equal(answer.ok, false);
      if (!answer.ok) assert.equal(answer.rejected.why, "signed_out");
      assert.equal(phone.pill.status.waiting, 0);
      // Forgotten: the rows, the runs, what a screen shows.
      assert.equal(phone.engine.copy.size(), 0);
      assert.equal(phone.engine.threads.runs.size, 0);
      await until(() => list.at(-1)?.length === 0, 1_000, "the list emptied");
      assert.equal(phone.pill.thread(thread)?.pieces.length, 0);
      watch.stop();
      // It dials no more, and nothing it held is sent again.
      await sleep(600);
      assert.equal((await hub.ask("stats")).dialled, dialled, "a signed-out device dialled again");
      const record = await hub.ask("copy");
      assert.ok(!JSON.stringify(record.rows).includes("From a revoked phone"), "a command of a revoked device was applied");
      // The device's own database holds nothing.
      const disk = new IdbDisk("revoked-phone");
      assert.equal(await disk.loadFirst(), null);
      disk.close();

      // The other device goes on.
      await assertEqualsRecord(hub, desk.engine);
      assert.equal(desk.pill.status.signedOut, undefined);
    } finally {
      await phone.close();
      await desk.close();
    }
  } finally {
    await hub.stop();
  }
});

test("a device revoked while it was away is told at its hello, and its commands made offline are never sent", async () => {
  const hub = await StandIn.start();
  try {
    const thread = (await hub.ask("thread", { title: "A thread" })).id as string;
    await hub.ask("pair", { token: "tablet" });
    const first = await startLocal({ url: hub.url, token: "tablet", disk: new IdbDisk("revoked-tablet"), ...quick });
    await assertEqualsRecord(hub, first.engine);
    await hub.ask("offline", { on: true });
    await until(() => first.engine.line.state !== "open");
    first.pill.send("thread.rename", { thread, title: "Made offline" });
    await until(() => first.pill.status.waiting === 1);
    await first.close();

    await hub.ask("revoke", { token: "tablet" });
    await hub.ask("offline", { on: false });
    const second = await startLocal({ url: hub.url, token: "tablet", disk: new IdbDisk("revoked-tablet"), offline: true, ...quick });
    try {
      assert.ok(second.engine.copy.size() > 0, "it drew from the device first");
      second.engine.handle({ op: "online" });
      await until(() => second.pill.status.signedOut !== undefined, 3_000, "the tablet shown signed out");
      assert.equal(second.engine.copy.size(), 0);
      await sleep(200);
      const record = await hub.ask("copy");
      assert.ok(!JSON.stringify(record.rows).includes("Made offline"));
    } finally {
      await second.close();
    }
  } finally {
    await hub.stop();
  }
});

/** The browser's databases, to a tab that is frozen once `freeze` is called: no connection it holds steps aside any more. */
function freezable() {
  const held: IDBDatabase[] = [];
  const factory = {
    open(name: string, version?: number) {
      const asked = indexedDB.open(name, version);
      asked.addEventListener("success", () => held.push(asked.result));
      return asked;
    },
  } as unknown as IDBFactory;
  return {
    factory,
    freeze: () => held.forEach((db) => (db.onversionchange = null)),
    /** The tab is gone, and all it held open with it: a delete still waiting on it ends. */
    gone: () => held.forEach((db) => db.close()),
  };
}

/** What a tab paired again meets as it deletes the copy. */
const deleted = (name: string) =>
  new Promise<string>((resolve) => {
    const asked = indexedDB.deleteDatabase(`pill-sync:${name}`);
    asked.onsuccess = () => resolve("deleted");
    asked.onblocked = () => resolve("held open");
    asked.onerror = () => resolve("failed");
  });

/** One browser's locks, as `navigator.locks` grants them: in order, each until what it was given to is done. */
function oneLock(): Locks {
  let held = false;
  const queue: Array<() => void> = [];
  return {
    async request(_name, options, fn) {
      if (held && options.ifAvailable) return fn(null);
      if (held) await new Promise<void>((resolve) => queue.push(resolve));
      held = true;
      try {
        return await fn({});
      } finally {
        const next = queue.shift();
        if (next) next();
        else held = false;
      }
    },
  };
}

test("a tab signed out, left open and frozen, holds up no delete of the copy: the one that wrote, one that read, and one that took over", async () => {
  const hub = await StandIn.start();
  try {
    const thread = (await hub.ask("thread", { title: "A thread" })).id as string;
    await hub.ask("say", { thread, count: 10, per_block: 5 });
    await hub.ask("pair", { token: "browser" });
    const name = "revoked-frozen";
    const locks = oneLock();
    const [writing, reading] = [freezable(), freezable()];
    const writer = await startLocal({ url: hub.url, token: "browser", disk: new IdbDisk(name, writing.factory), locks, ...quick });
    await assertEqualsRecord(hub, writer.engine);
    await sleep(100); // saved
    const reader = await startLocal({ url: hub.url, token: "browser", disk: new IdbDisk(name, reading.factory), locks, ...quick });
    try {
      await assertEqualsRecord(hub, reader.engine);
      assert.deepEqual([writer.pill.status.writer, reader.pill.status.writer], [true, false]);
      await hub.ask("revoke", { token: "browser" });
      for (const tab of [writer, reader]) {
        await until(() => tab.pill.status.signedOut !== undefined, 3_000, "the tab shown signed out");
        // What it does with its disk as it signs out is done.
        await tab.engine.saveNow();
      }
      writing.freeze();
      reading.freeze();
      assert.equal(await deleted(name), "deleted", "as they were signed out");

      // The one that wrote goes, with something of the copy on the device: the other forgets it, and lets go again.
      const left = new IdbDisk(name);
      await left.putCommand({ n: 1, id: "left", name: "thread.rename", args: { thread, title: "Left" }, made: 1 });
      await writer.close();
      await until(() => reader.pill.status.writer === true, 3_000, "the other tab taking over");
      assert.deepEqual(await left.loadOutbox(), [], "forgotten as it took over");
      left.close();
      reading.freeze();
      assert.equal(await deleted(name), "deleted", "as it took over");
    } finally {
      await writer.close();
      await reader.close();
      writing.gone();
      reading.gone();
    }
  } finally {
    await hub.stop();
  }
});
