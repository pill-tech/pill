// What an integration's page draws once its rows have come (`settings/integrations/rows.ts` `useCameOnce`): said from
// the first load on, so a row added later, a key before it is a row, never takes back what the page says; and asked
// again for another hub, whose switch is told while the last hub's rows still stand, never for the same one gone back.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, createSignal, flush } = await import(SOLID);
const [{ useCameOnce }, { hubSwitched }, { resetWriteLanes, sessionWatch }] = await loadMany(["settings/integrations/rows", "shell/hubSwitch", "settings/writeLane"], {
  "solid-js": `import { createEffect, createMemo, createSignal, onCleanup } from ${JSON.stringify(SOLID)};`,
  "../../sync": "const useRows = () => () => [], useRowsLoaded = () => ({ rows: () => [], loaded: () => false });",
  "../shared": "const shared = (make) => make;",
});

function drawn(first) {
  const [loaded, setLoaded] = createSignal(first);
  const [came, dispose] = createRoot((end) => [useCameOnce(loaded), end]);
  flush();
  return { came, dispose, set: setLoaded, load: (is) => (setLoaded(is), flush()) };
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

/** Each status as `sync.ts` takes it: the switch told first, then what the page reads `loaded` off. */
function line(d) {
  const fresh = sessionWatch();
  return (rev, hubKey, caughtUp, phase, flushed = true) => {
    if (fresh({ rev, hubKey, caughtUp, sync: { phase } })) resetWriteLanes(fresh.wentBack());
    d.set(caughtUp);
    if (flushed) flush();
  };
}

test("the same hub back at an older revision, its rows never seen to go: still kept, so the first profile added blinks nothing", () => {
  const d = drawn(true);
  const say = line(d);
  say(200, "hpk_a", true, "ready");
  // Restored: emptied, sent whole and caught up, its statuses all in before the page draws once.
  say(0, "hpk_a", false, "core", false);
  say(150, "hpk_a", true, "ready");
  d.load(false);
  assert.equal(d.came(), true, "a row on its way takes nothing back");
  // A catch-up that keeps `caughtUp` while it goes, ended lower still.
  d.load(true);
  say(100, "hpk_a", true, "history");
  say(90, "hpk_a", true, "ready");
  d.load(false);
  assert.equal(d.came(), true);
  d.dispose();
});

test("another hub said by its status, at a lower revision: the last hub's rows are not taken for its own", () => {
  const d = drawn(true);
  const say = line(d);
  say(200, "hpk_a", true, "ready");
  say(200, "hpk_b", true, "reconnecting");
  assert.equal(d.came(), true, "the last hub's are still drawn");
  say(0, "hpk_b", false, "core");
  assert.equal(d.came(), false, "the next one's have not come");
  say(40, "hpk_b", true, "ready");
  d.load(false);
  assert.equal(d.came(), true, "and are kept once they have");
  d.dispose();
});
