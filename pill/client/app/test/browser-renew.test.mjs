// A test browser's `renew` (browser.mjs): the page again in a tab of its own, with the scripts `app.send` put on every
// load of the old one. Chrome holds those by the tab, so they were lost, and layout-lint's Memory walk then waited 30s
// for a stand-in that was not there (`window.__mem?.on`), only on a Chrome whose mouse a renewed tab brings back.
// Renewed here by name, so it is checked on every Chrome.
import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp, pageScripts } from "./browser.mjs";
import { reload, sessionsIn } from "./memory-layer.mjs";

const ADD = "Page.addScriptToEvaluateOnNewDocument";
const REMOVE = "Page.removeScriptToEvaluateOnNewDocument";

/** A browser that numbers each tab's scripts from 1, as Chrome does; `tabs` is what each tab holds. */
function chrome() {
  const tabs = {};
  const send = async (method, params, tab) => {
    const t = (tabs[tab] ??= { n: 0, scripts: new Map() });
    if (method === ADD) return t.scripts.set(String(++t.n), params.source), { identifier: String(t.n) };
    if (method === REMOVE && !t.scripts.delete(params.identifier)) throw new Error("Script not found");
    return { method, params, tab };
  };
  return { send, holds: (tab) => [...(tabs[tab]?.scripts.values() ?? [])] };
}

test("a page's scripts go to its next tab, in order, but for one taken off; each keeps its name", async () => {
  const { send, holds } = chrome();
  let tab = "one";
  const scripts = pageScripts(send, () => tab);
  const a = await scripts.send(ADD, { source: "a" });
  const b = await scripts.send(ADD, { source: "b" });
  const c = await scripts.send(ADD, { source: "c" });
  await scripts.send(REMOVE, a);
  assert.deepEqual(holds("one"), ["b", "c"]);

  tab = "two";
  await scripts.again();
  assert.deepEqual(holds("two"), ["b", "c"]);
  // Chrome's own number for `d` here is the one `c` had in the first tab: each name still takes off its own script.
  const d = await scripts.send(ADD, { source: "d" });
  await scripts.send(REMOVE, c);
  assert.deepEqual(holds("two"), ["b", "d"]);
  await scripts.send(REMOVE, b);
  await scripts.send(REMOVE, d);
  assert.deepEqual(holds("two"), []);

  tab = "three";
  await scripts.again();
  assert.deepEqual(holds("three"), []);
  await assert.rejects(scripts.send(REMOVE, c), /Script not found/, "one already taken off is refused, as Chrome refuses it");
  assert.deepEqual(await scripts.send("Page.navigate", { url: "x" }), { method: "Page.navigate", params: { url: "x" }, tab: "three" }, "any other call goes as it is");
});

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
