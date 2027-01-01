// What an integration's page draws once its rows have come (`settings/integrations/rows.ts` `useCameOnce`): said from
// the first load on, so a row added later, a key before it is a row, never takes back what the page says; and asked
// again for another hub, whose switch is told while the last hub's rows still stand.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, createSignal, flush } = await import(SOLID);
const [{ useCameOnce }, { hubSwitched }] = await loadMany(["settings/integrations/rows", "shell/hubSwitch"], {
  "solid-js": `import { createEffect, createMemo, createSignal, onCleanup } from ${JSON.stringify(SOLID)};`,
  "../../sync": "const useRows = () => () => [], useRowsLoaded = () => ({ rows: () => [], loaded: () => false });",
  "../shared": "const shared = (make) => make;",
});

function drawn(first) {
  const [loaded, setLoaded] = createSignal(first);
  const [came, dispose] = createRoot((end) => [useCameOnce(loaded), end]);
  flush();
  return { came, dispose, load: (is) => (setLoaded(is), flush()) };
}

test("not before the first load; then a row on its way, or a line that drops, takes nothing back", () => {
  const d = drawn(false);
  assert.equal(d.came(), false);
  d.load(true);
  assert.equal(d.came(), true);
  d.load(false);
  assert.equal(d.came(), true);
  d.dispose();
});

test("opened with the rows there: the same", () => {
  const d = drawn(true);
  assert.equal(d.came(), true);
  d.load(false);
  assert.equal(d.came(), true);
  d.dispose();
});

test("another hub: asked again, the last hub's rows, still standing as it is told, never taken for the next one's", () => {
  const d = drawn(true);
  hubSwitched();
  flush();
  assert.equal(d.came(), true, "the last hub's are still drawn");
  d.load(false);
  assert.equal(d.came(), false, "the next one's have not come");
  d.load(true);
  d.load(false);
  assert.equal(d.came(), true, "and are kept once they have");
  d.dispose();
  hubSwitched();
});
