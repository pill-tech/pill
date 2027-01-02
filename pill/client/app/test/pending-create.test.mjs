// The row a thread is drawn by from the frame it is sent (thread/pendingCreate.ts), and what it is called until the hub
// names it (thread/firstTitle.ts): shown while the device's copy has none, replaced by the hub's, gone once refused, and
// never kept over a reload (the worker's own drawn row is: sync/src/predict.ts, sync/test/title.test.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SYNC = { "@pill/sync": 'import { titleFrom } from "../../../sync/src/title";' };
const P = await load("thread/pendingCreate");
const [F] = await loadMany(["thread/firstTitle"], SYNC);
const { cases } = JSON.parse(readFileSync(resolve(here, "../../../crates/proto/fixtures/thread_titles.json"), "utf8"));

const T = "thr_01JD0000000000000000000001";
const SENT = { id: T, project: null, title: "Plan the launch", model: "m-1", harness: "claude-code", effort: "high", place: null, target: "node:nod_a", state: "asleep", queued: [], rev: 0, created_rev: 0 };
const note = (row = SENT) => P.notePendingCreate(T, { project: null, row });

test("shown: the row as it was sent while the copy has none, the same object each time", () => {
  assert.equal(P.drawnRow(T, undefined), undefined, "not started here: as the copy has it");
  assert.equal(P.drawnRow(T, null), null);
  note();
  assert.equal(P.startedHere(T), true);
  assert.equal(P.drawnRow(T, undefined), SENT);
  assert.equal(P.drawnRow(T, null), SENT, "the worker answered before it had drawn its own");
  P.forgetPendingCreate(T);
});

test("the device's own drawn row stands, with what it does not say as it was sent", () => {
  note();
  const held = { id: T, title: "", model: null, harness: null, target: null, state: "asleep", queued: [{ id: "cmd_1", local: true }], bumped_rev: 9, rev: 0 };
  const drawn = P.drawnRow(T, held);
  assert.deepEqual([drawn.title, drawn.model, drawn.harness, drawn.effort, drawn.target], ["Plan the launch", "m-1", "claude-code", "high", "node:nod_a"]);
  assert.deepEqual([drawn.queued, drawn.bumped_rev], [held.queued, 9], "what it does say is the copy's");
  assert.equal(P.drawnRow(T, held), drawn, "one object for one row");
  assert.ok(P.pendingCreate(T, held), "still waiting on the hub");
  P.forgetPendingCreate(T);
});

test("replaced: the hub's row, but for its name until the hub gives it one", () => {
  note();
  const made = { id: T, title: "", model: "m-hub", harness: "codex", target: null, rev: 4, created_rev: 4 };
  const drawn = P.drawnRow(T, made);
  assert.deepEqual([drawn.title, drawn.model, drawn.harness, drawn.target, drawn.rev], ["Plan the launch", "m-hub", "codex", null, 4]);
  assert.equal(P.startedHere(T), false, "the hub has it");
  assert.equal(P.pendingCreate(T, made), null);
  assert.equal(P.pendingCreate(T, undefined), null);
  assert.equal(P.drawnRow(T, null), null, "removed since: not brought back");
  const named = { ...made, title: "Launch plan", rev: 5 };
  assert.equal(P.drawnRow(T, named), named, "named: the hub's row whole");
  assert.equal(P.drawnRow(T, made), made, "and nothing of what was sent is kept");
});

test("the composer reading the hub's row first keeps the name too", () => {
  note();
  const made = { id: T, title: "", rev: 4 };
  assert.equal(P.pendingCreate(T, made), null);
  assert.equal(P.drawnRow(T, made).title, "Plan the launch");
  P.forgetPendingCreate(T);
  assert.equal(P.drawnRow(T, made), made);
});

test("refused: gone, and whoever draws it is told, once", () => {
  note();
  let told = 0;
  const off = P.onPendingGone(T, () => told++);
  P.forgetPendingCreate(T);
  assert.equal(told, 1);
  assert.equal(P.drawnRow(T, undefined), undefined);
  assert.equal(P.startedHere(T), false);
  P.forgetPendingCreate(T);
  assert.equal(told, 1, "nothing there to let go of");
  off();
  note();
  P.forgetPendingCreate(T);
  assert.equal(told, 1, "no longer drawn: not told");
});

test("reloaded: none of it is kept here", async () => {
  note();
  const again = await load("thread/pendingCreate");
  assert.equal(again.drawnRow(T, undefined), undefined);
  assert.equal(again.startedHere(T), false);
  P.forgetPendingCreate(T);
});

const titles = { thr_01JD0000000000000000000001: "Audit" };
const title = (text, more = {}) => F.firstTitle({ text, ...more }, (id) => titles[id] ?? "");

test("a name from the first message is the hub's, on the hub's own cases", () => {
  assert.ok(cases.length > 12);
  for (const c of cases) assert.equal(title(c.text), c.title, JSON.stringify(c.text));
});

test("the composer's chips read as the hub will read the links it makes of them", () => {
  assert.equal(title(`Look at [[pill:ref:thread:${T}]] please`), "Look at Audit please");
  assert.equal(title("[[pill:att:att_01JD0000000000000000000001:shot.png]] is wrong"), "shot.png is wrong");
  assert.equal(title("Read [[pill:file:nod_01JD0000000000000000000001:/work/notes/plan.md]]"), "Read plan.md");
  assert.equal(title("Say `[[pill:ref:thread:thr_01JD0000000000000000000001]]` as written"), "Say `[[pill:ref:thread:thr_01JD0000000000000000000001]]` as…", "in code it is the writer's own text");
  assert.equal(title("Look at [[pill:ref:thread:thr_01JD0000000000000000000002]]"), "", "a title never seen here: not guessed");
});

test("dictated, or with a brief after it: named by the member's own first line", () => {
  assert.equal(title("ship the fix tonight\n\n(Dictated, not typed.)"), "ship the fix tonight");
  assert.equal(title("go\n\nBrief: plugin, Linear\nConnect it."), "go");
});

test("no words: what it is about, as the hub says it", () => {
  assert.equal(title("", { refs: [{ title: "Payments" }], notes: 2 }), "About Payments");
  assert.equal(title(" ", { notes: 1 }), "A comment");
  assert.equal(title("", { notes: 3 }), "3 comments");
  assert.equal(title("", { files: 1 }), "A file");
  assert.equal(title("", { files: 2 }), "2 files");
  assert.equal(title(""), "");
});
