// A notice's project, one rule for the Inbox and an overview's Notices (`asks/noticeProject.ts`, Step 4 P2-3): the
// project it names, else that of its thread (who posted it, else the one it is about), else none (Home's). A notice
// posted without naming its project is listed in that project's overview as in its Inbox, and opens in it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (rel) => readFileSync(resolve(SRC, rel), "utf8");

// The real `sync.ts` over a copy stood in for, and solid-js's browser build (Node's own runs no effects).
const require = createRequire(import.meta.url);
const solidUrl = pathToFileURL(join(dirname(require.resolve("solid-js/package.json")), "dist/solid.js")).href;
const { createRoot, createSignal, flush } = await import(solidUrl);
globalThis.Worker = class {};
/** The device's copy: the rows watched, each answered for when the test says so. */
const watched = new Map();
const tell = (id, row, pending = false) => {
  const w = watched.get(id);
  Object.assign(w, { row, has: true, pending });
  for (const f of [...w.fns]) f(row, pending);
};
const copy = {
  status: { line: "open", caughtUp: true },
  onStatus() {},
  onLineOpen() {},
  watchOtherItemCounts() {},
  onCaughtUp() {},
  until: () => new Promise(() => {}),
  row: (_kind, id) => watched.get(id)?.row,
  watchRow: (_kind, id, fn) => {
    let w = watched.get(id);
    if (!w) watched.set(id, (w = { fns: new Set(), has: false }));
    else if (w.has) fn(w.row, w.pending);
    w.fns.add(fn);
    return () => (w.fns.delete(fn), w.fns.size || watched.delete(id));
  },
};
globalThis.__pillFake = { start: async () => copy };
const [N, sync] = await loadMany(["asks/noticeProject", "sync"], {
  "@pill/sync": "const Pill = globalThis.__pillFake;",
  "solid-js": `import { createEffect, createMemo, createSignal, untrack } from "${solidUrl}";`,
});
await sync.start("wss://hub.test", "token", null);
const settle = async () => {
  flush();
  await new Promise((r) => setTimeout(r));
  flush();
};

test("the project it names, else its thread's, else Home's", () => {
  const threads = new Map([["thr_1", "prj_b"], ["thr_2", ""]]);
  assert.equal(N.noticeProjectOf({ id: "ntc_1", project: "prj_a", from: { kind: "thread", thread: "thr_1" } }, threads), "prj_a", "the one it names first");
  assert.equal(N.noticeProjectOf({ id: "ntc_2", from: { kind: "thread", thread: "thr_1" } }, threads), "prj_b", "its posting thread's");
  assert.equal(N.noticeProjectOf({ id: "ntc_3", from: { kind: "thread", thread: "thr_2" } }, threads), "", "a Home thread's: Home");
  assert.equal(N.noticeProjectOf({ id: "ntc_4", from: { kind: "thread", thread: "thr_9" } }, threads), "", "its thread not held yet");
  assert.equal(N.noticeProjectOf({ id: "ntc_5" }, threads), "");
  // The hub's and a member's: no thread posted it, so the one it is about.
  assert.equal(N.noticeProjectOf({ id: "ntc_6", from: { kind: "hub" }, thread: "thr_1" }, threads), "prj_b", "the hub's, about a project's thread");
  assert.equal(N.noticeProjectOf({ id: "ntc_7", from: { kind: "member", member: "mem_1" }, thread: "thr_1" }, threads), "prj_b", "a member's, about it");
  assert.equal(N.noticeProjectOf({ id: "ntc_8", from: { kind: "hub" }, thread: "thr_2" }, threads), "", "about a Home thread: Home");
  assert.equal(N.noticeProjectOf({ id: "ntc_9", project: "prj_a", from: { kind: "hub" }, thread: "thr_1" }, threads), "prj_a", "the one it names still first");
  // Who posted it comes before what it is about, as Notice Focus reads it (`fromThread`, NoticeView.tsx).
  assert.equal(N.noticeProjectOf({ id: "ntc_10", from: { kind: "thread", thread: "thr_2" }, thread: "thr_1" }, threads), "", "posted by a Home thread about a project's: Home");
  assert.deepEqual(N.noticeThreadsOf([{ from: { thread: "thr_1" } }, { from: { thread: "thr_1" } }, {}, { from: { kind: "hub" }, thread: "thr_3" }, { from: { thread: "thr_2" }, thread: "thr_1" }]), ["thr_1", "thr_3", "thr_2"], "every thread the rule reads, once");
});

test("the posters are in once the copy has answered for each: one deleted is answered for at once, one on its way is waited for", async () => {
  const [notices, setNotices] = createSignal([
    { id: "ntc_1", from: { kind: "thread", thread: "thr_here" } },
    { id: "ntc_2", from: { kind: "thread", thread: "thr_gone" } },
    { id: "ntc_3", project: "prj_a", from: { kind: "thread", thread: "thr_named" } },
  ]);
  let use;
  const dispose = createRoot((d) => ((use = N.useNoticeProject(notices)), d));
  await settle();
  assert.deepEqual([...watched.keys()], ["thr_here", "thr_gone"], "a notice that names its project asks no thread");
  assert.equal(use.postersIn(), false, "nothing answered yet");
  tell("thr_here", { id: "thr_here", project: "prj_b" });
  await settle();
  assert.equal(use.postersIn(), false, "one is still to come");
  tell("thr_gone", null);
  await settle();
  assert.equal(use.postersIn(), true, "the copy holds none: no wait is left to run out");
  assert.deepEqual(notices().map(use.projectOf), ["prj_b", "", "prj_a"]);
  // Another notice, its thread not answered for: waited for again, a delete drawn ahead of the hub included.
  setNotices((l) => [...l, { id: "ntc_4", from: { kind: "thread", thread: "thr_new" } }]);
  await settle();
  assert.equal(use.postersIn(), false);
  tell("thr_new", null, true);
  await settle();
  assert.equal(use.postersIn(), false, "gone by this device's own command, unanswered");
  tell("thr_new", { id: "thr_new", project: "prj_c" });
  await settle();
  assert.deepEqual([use.postersIn(), use.projectOf(notices()[3])], [true, "prj_c"]);
  // A thread already answered for elsewhere on screen is known as it is asked.
  setNotices([{ id: "ntc_2", from: { kind: "thread", thread: "thr_gone" } }]);
  await settle();
  assert.equal(use.postersIn(), true);
  setNotices([]);
  await settle();
  assert.equal(use.postersIn(), true, "none to ask");
  dispose();
  assert.equal(watched.size, 0, "every watch let go");
});

test("the Inbox and the overview both file notices by it", () => {
  assert.match(read("asks/NeedsYou.tsx"), /const \{ projectOf: noticeProject, postersIn: postersHeld \} = useNoticeProject\(noticeRows\);/);
  const g = read("glance/Glance.tsx");
  assert.match(g, /const \{ projectOf \} = useNoticeProject\(rows\);/);
  assert.match(g, /\(!props\.project \|\| projectOf\(n\) === props\.project\)/);
  assert.match(g, /<NoticeLine notice=\{n\(\)\} project=\{props\.projectOf\(n\(\)\)\}/, "its mark and where it opens follow the same project");
  assert.doesNotMatch(g, /str\(n\.project\) === props\.project/);
});
