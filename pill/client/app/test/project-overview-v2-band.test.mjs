// The band at the head of a project's Overview (project/nowLists.ts): which list it opens on, which the switch names, and
// that it never changes list by itself. Pure; the component's own wiring is read as source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const B = await load("project/nowLists");
const n = (waiting, working, notices) => ({ waiting, working, notices });
const band = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/project/NowBand.tsx"), "utf8");

test("opens on what waits, else on the work, else on what was told; on nothing with none", () => {
  assert.equal(B.opensOn(n(5, 12, 3)), "waiting");
  assert.equal(B.opensOn(n(0, 12, 3)), "working");
  assert.equal(B.opensOn(n(0, 0, 3)), "notices");
  assert.equal(B.opensOn(n(0, 0, 0)), null);
});

test("a list is named only while it has something, or is the open one", () => {
  assert.deepEqual(B.nowShown(n(5, 12, 3), "waiting"), ["waiting", "working", "notices"]);
  assert.deepEqual(B.nowShown(n(5, 0, 3), "waiting"), ["waiting", "notices"]);
  assert.deepEqual(B.nowShown(n(0, 12, 0), "working"), ["working"], "one left: a heading");
  assert.deepEqual(B.nowShown(n(0, 12, 3), "waiting"), ["waiting", "working", "notices"], "emptied while open: it stays, and says so");
});

test("nothing in any: no band, but under a pointer, where what is below must not slide up", () => {
  assert.deepEqual(B.nowShown(n(0, 0, 0), "waiting"), []);
  assert.deepEqual(B.nowShown(n(0, 0, 0), "waiting", true), ["waiting"]);
  assert.deepEqual(B.nowShown(n(0, 0, 0), null, true), []);
});

test("the rows are an overview's own, drawn anew on each switch, so their guard counts every one as just moved", () => {
  for (const [k, rows] of [["waiting", "AskRows"], ["working", "WorkRows"], ["notices", "NoticeRows"]]) assert.match(band, new RegExp(`<Match when=\\{k\\(\\) === "${k}"\\}>\\s*<${rows} `), rows);
  assert.doesNotMatch(band, /answerRows|answerOf/, "no answer of its own");
});
