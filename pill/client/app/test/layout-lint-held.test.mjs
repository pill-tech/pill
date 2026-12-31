// What layout-lint's Pinned & Settled view compares before and after it pins and settles (HELD_SNAPSHOT, heldDiff), on a
// live hub: a hidden discussion the hub settles on its own meanwhile (a Hive check-in, opened every ten minutes) is no
// change of the lint's, and every change the lint could leave behind is still said.
//
//   CHROME=/path/to/chrome-headless-shell node --test test/layout-lint-held.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { HELD_SNAPSHOT, heldDiff } from "./layout-lint.mjs";

test("a check-in the hub settles meanwhile is no change; a discussion settled or pinned is", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp", 30_000);
    const held = async () => {
      const read = await app.run(HELD_SNAPSHOT(project));
      assert.equal(read.unread, undefined, "the hub said what it holds");
      return read;
    };
    const send = async (name, args) => {
      const a = await app.run(`__pill.the().send(${JSON.stringify(name)}, ${JSON.stringify(args)}).answer`);
      assert.notEqual(a?.ok, false, `${name}: ${a?.reason}`);
    };
    const create = async (title, origin) => {
      const id = await app.run(`__pill.the().newId("thr_")`);
      await send("thread.create", { id, project, title, ...(origin ? { origin } : {}) });
      return id;
    };

    const checkIn = await create("Hive check-in", { kind: "hub", why: "Hive check-in", hidden: true, scope: { kind: "project", project } });
    const mine = await create("Held: a discussion of the project's own");
    const before = await held();

    await send("thread.archive", { thread: checkIn });
    assert.deepEqual(heldDiff(before, await held()), [], "the hub's own check-in settled");

    await send("thread.pin", { thread: mine, on: true });
    assert.deepEqual(heldDiff(before, await held()), [`pinned: gained ${mine}`]);
    await send("thread.pin", { thread: mine, on: false });
    await send("thread.archive", { thread: mine });
    assert.deepEqual(heldDiff(before, await held()), [`archived: gained ${mine}`]);
    await send("thread.unarchive", { thread: mine });
    assert.deepEqual(heldDiff(before, await held()), [], "put back");
  } finally {
    await app.close();
  }
});
