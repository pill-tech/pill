// What an integration's page draws once its rows have come (`settings/integrations/rows.ts` `useCameOnce`): said from
// the first load on, so a row added later, a key before it is a row, never takes back what the page says; and asked
// again for another hub, whose switch is told while the last hub's rows still stand, never for the same one gone back.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, createSignal, flush } = await import(SOLID);
const [{ useCameOnce }, { hubSwitched }, { resetWriteLanes, sessionWatch }, { rowsLine }] = await loadMany(["settings/integrations/rows", "shell/hubSwitch", "settings/writeLane", "shell/hubRows"], {
  "solid-js": `import { createEffect, createMemo, createSignal, onCleanup } from ${JSON.stringify(SOLID)};`,
  "../../sync": "const useRows = () => () => [], useRowsLoaded = () => ({ rows: () => [], loaded: () => false });",
  "../shared": "const shared = (make) => make;",
});

/** `loaded` says yes only of a copy caught up, so the engine's catch-up is told with it, as `sync.ts` tells it. */
function drawn(first) {
  const rows = rowsLine();
  if (first) rows.caughtUp({ hubKey: "hpk_a" });
  const [loaded, setLoaded] = createSignal(first);
  const [came, dispose] = createRoot((end) => [useCameOnce(loaded), end]);
  flush();
  return { came, dispose, rows, set: setLoaded, load: (is) => (setLoaded(is), flush()) };
}

test("not before the first load; then a row on its way, or a line that drops, takes nothing back", () => {
  const d = drawn(false);
  assert.equal(d.came(), false);
  d.rows.caughtUp({ hubKey: "hpk_a" });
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
  d.rows.caughtUp({ hubKey: "hpk_b" });
  d.load(true);
  d.load(false);
  assert.equal(d.came(), true, "and are kept once they have");
  d.dispose();
  hubSwitched();
});

/**
 * Each status as `client.ts` and `sync.ts` take it: a catch-up's own edge as it comes, then the status as the page is
 * told it, the switch first. `told: false`: held back from the page (a resume), its edge still said.
 */
function line(d) {
  let fresh = sessionWatch();
  let rows = rowsLine();
  let was = false;
  const say = (rev, hubKey, caughtUp, phase, { flushed = true, told = true, signedOut } = {}) => {
    const s = { rev, hubKey, caughtUp, sync: { phase }, ...(signedOut ? { signedOut } : {}) };
    if (caughtUp && !was) rows.caughtUp(s);
    was = caughtUp;
    if (!told) return;
    if (fresh(s)) resetWriteLanes(fresh.wentBack());
    d.set(caughtUp);
    rows.status(s);
    if (flushed) flush();
  };
  /** Another engine starts (`start`): a switch of its own, its statuses watched anew. */
  say.start = () => {
    resetWriteLanes();
    fresh = sessionWatch();
    rows = rowsLine();
    was = false;
  };
  return say;
}

test("the same hub back at an older revision, its rows never seen to go: still kept, so the first profile added blinks nothing", () => {
  const d = drawn(true);
  const say = line(d);
  say(200, "hpk_a", true, "ready");
  // Restored: emptied, sent whole and caught up, its statuses all in before the page draws once.
  say(0, "hpk_a", false, "core", { flushed: false });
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

test("another hub's statuses all in before the page draws once: its rows are kept as its own, so the first profile added blinks nothing", () => {
  const d = drawn(true);
  const say = line(d);
  say(200, "hpk_a", true, "ready");
  say(200, "hpk_b", true, "reconnecting", { flushed: false });
  say(0, "hpk_b", false, "core", { flushed: false });
  say(40, "hpk_b", true, "ready");
  assert.equal(d.came(), true);
  d.load(false);
  assert.equal(d.came(), true, "a row on its way takes nothing back");
  d.dispose();
});

test("signed out and back in before the page draws once: the same", () => {
  const d = drawn(true);
  const say = line(d);
  say(200, "hpk_a", true, "ready");
  say(0, "hpk_a", false, "offline", { flushed: false, signedOut: "signed out" });
  say.start();
  say(0, "hpk_a", false, "core", { flushed: false });
  say(200, "hpk_a", true, "ready");
  d.load(false);
  assert.equal(d.came(), true);
  d.dispose();
});

test("another hub's catch-up told before the status that says the switch, held back for a resume: counted for it", () => {
  const d = drawn(true);
  const say = line(d);
  say(200, "hpk_a", true, "ready");
  say(0, "hpk_b", false, "core", { told: false });
  say(40, "hpk_b", true, "ready", { told: false });
  say(40, "hpk_b", true, "ready");
  d.load(false);
  assert.equal(d.came(), true);
  d.dispose();
});

test("a switch in the same flush as the last hub's own catch-up: its rows are still never taken for the next one's", () => {
  const d = drawn(false);
  const say = line(d);
  say(200, "hpk_a", false, "core");
  say(200, "hpk_a", true, "ready", { flushed: false });
  say(200, "hpk_b", true, "reconnecting");
  assert.equal(d.came(), true, "the last hub's are still drawn");
  say(0, "hpk_b", false, "core");
  assert.equal(d.came(), false, "the next one's have not come");
  d.dispose();
});

test("the line tells it so (`sync.ts`): a catch-up as it comes, a status after the switch it says", () => {
  const src = readFileSync(new URL("../src/sync.ts", import.meta.url), "utf8");
  assert.match(src, /pill\.onCaughtUp\(\(\) => hubRows\.caughtUp\(engine\.status\)\);/);
  assert.match(src, /if \(fresh\(s\)\) resetWriteLanes\(fresh\.wentBack\(\)\);\s*setStatus\(s\);\s*hubRows\.status\(s\);/);
});
