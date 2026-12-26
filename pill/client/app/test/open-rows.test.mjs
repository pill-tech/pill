// The rows an open model picker shows (`kit/openRows.ts`), with no page: the catalogue as it was at the open, or, opened
// before the catalogue came, the first rows that come and no later ones; shut, the catalogue is not read at all.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { load } from "./ts.mjs";

// Node resolves solid-js to its server build, which runs no effect: this needs the browser's.
const require = createRequire(import.meta.url);
const solidUrl = pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href;
const { createRoot, createSignal, flush } = await import(solidUrl);
const { openRows } = await load("kit/openRows", { "solid-js": `import { createEffect, createSignal, untrack } from ${JSON.stringify(solidUrl)};` });

/** A picker's open and a catalogue behind it, with how often the catalogue is read. */
function stage(first) {
  return createRoot((dispose) => {
    const [open, setOpen] = createSignal(false);
    const [cat, setCat] = createSignal(first);
    let reads = 0;
    const held = openRows(open, () => (reads++, cat()));
    flush();
    return {
      dispose,
      rows: held.rows,
      reads: () => reads,
      cat: (next) => (setCat(next), flush()),
      // As `ModelPicker` opens: the rows taken, then the open said.
      open: () => (held.take(), setOpen(true), flush()),
      shut: () => (setOpen(false), flush()),
    };
  });
}

test("opened before the catalogue came: its first rows fill the open picker, and those stay", () => {
  const s = stage([]);
  s.open();
  assert.deepEqual(s.rows(), []);
  s.cat([]);
  assert.deepEqual(s.rows(), [], "still none: still waiting");
  const came = ["a", "b"];
  s.cat(came);
  assert.equal(s.rows(), came);
  const reads = s.reads();
  s.cat(["c", "a", "b"]);
  assert.equal(s.rows(), came, "no row moves once there are some");
  assert.equal(s.reads(), reads, "nor is the catalogue read again");
  s.dispose();
});

test("opened with a catalogue: its rows as they are, never watched", () => {
  const was = ["a"];
  const s = stage(was);
  s.open();
  assert.equal(s.rows(), was);
  const reads = s.reads();
  s.cat(["a", "b"]);
  s.cat([]);
  assert.equal(s.rows(), was);
  assert.equal(s.reads(), reads, "read once, as it opened");
  s.dispose();
});

test("shut, the catalogue is never read: not before an open, nor after one that was still waiting", () => {
  const s = stage([]);
  s.cat(["a"]);
  s.cat([]);
  assert.equal(s.reads(), 0, "never opened");
  s.open();
  s.shut();
  const reads = s.reads();
  s.cat(["a"]);
  assert.equal(s.reads(), reads, "shut while waiting: it stops watching");
  assert.deepEqual(s.rows(), [], "and takes nothing");
  s.open();
  assert.deepEqual(s.rows(), ["a"], "the next open has them");
  s.dispose();
});
