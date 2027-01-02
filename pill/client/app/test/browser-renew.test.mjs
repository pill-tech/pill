// A test browser's `renew` (browser.mjs): the page again in a tab of its own, with the scripts `app.send` put on every
// load of the old one. Chrome holds those by the tab, so they were lost, and layout-lint's Memory walk then waited 30s
// for a stand-in that was not there (`window.__mem?.on`), only on a Chrome whose mouse a renewed tab brings back.
// Renewed here by name, so it is checked on every Chrome. What keeps the scripts is checked without one in
// page-scripts.test.mjs.
import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { reload, sessionsIn } from "./memory-layer.mjs";

const ADD = "Page.addScriptToEvaluateOnNewDocument";
const REMOVE = "Page.removeScriptToEvaluateOnNewDocument";

test("a renewed tab has the scripts of the one before it: a stand-in, and none taken off", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ hover: true, signal: t.signal });
  try {
    await app.send(ADD, { source: "globalThis.__kept = (globalThis.__kept ?? 0) + 1;" });
    const gone = await app.send(ADD, { source: "globalThis.__gone = true;" });
    await app.send(REMOVE, gone);
    await sessionsIn(app, { answers: false });
    await reload(app, { query: "?mode=ink" });
    const seen = "[globalThis.__kept, typeof globalThis.__gone, !!globalThis.__mem, globalThis.__PILL_TEST__]";
    assert.deepEqual(await app.run(seen), [1, "undefined", true, true], "the first tab");

    for (const mode of ["paper", "ink"]) {
      await app.renew();
      assert.deepEqual(await app.run(seen), [1, "undefined", true, true], "a renewed tab, each script once");
      // What the Memory walk does next, in its next theme: it waits for `window.__mem.on`.
      await reload(app, { query: `?mode=${mode}` });
    }
  } finally {
    await app.close();
  }
});
