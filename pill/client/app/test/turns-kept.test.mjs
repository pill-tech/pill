// The turns of a thread kept as they were while a reply streams (thread/blocks.ts `keepTurns`): the transcript is read
// whole for every piece, and each turn, block and action that says what it said before is the very object it was, so
// nothing is drawn or guessed again for it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { SYNC_FRAMES, load } from "./ts.mjs";

const { read, keepTurns, sameData, withBackground } = await load("thread/blocks", SYNC_FRAMES);

const me = { kind: "member", member: "mem_1" };
/** `n` turns of a message, a thought, two actions and a reply, ended. */
function told(n) {
  const out = [];
  let seq = 0;
  let block = 0;
  const put = (p) => out.push({ seq: ++seq, at: seq * 1000, block: ++block, ...p });
  for (let i = 0; i < n; i++) {
    put({ entry: { kind: "message", from: me, text: `Ask ${i}` } });
    put({ turn: { mark: "started", harness: "claude-code", model: "opus" } });
    put({ entry: { kind: "thinking", text: `Thought ${i}` } });
    put({ entry: { kind: "action", label: `Read a${i}.ts`, state: "done" } });
    put({ entry: { kind: "action", label: `Read b${i}.ts`, state: "done" } });
    put({ entry: { kind: "text", text: `Reply ${i}` } });
    put({ turn: { mark: "ended", outcome: "completed" } });
  }
  return { out, put, next: () => seq + 1 };
}
/** As it comes from the sync worker: every piece a new object. */
const posted = (pieces) => structuredClone(pieces);

test("a transcript read again with nothing new is the very list it was", () => {
  const { out } = told(20);
  const a = keepTurns(undefined, read(posted(out)));
  assert.equal(keepTurns(a, read(posted(out))), a);
});

test("a reply streaming at the end: its turn alone is new, and in it only the block that grew", () => {
  const { out, put } = told(20);
  put({ entry: { kind: "message", from: me, text: "Go on" } });
  put({ turn: { mark: "started", harness: "claude-code", model: "opus" } });
  put({ entry: { kind: "action", label: "Read c.ts", state: "done" } });
  put({ open: true, entry: { kind: "text", text: "So" } });
  let was = keepTurns(undefined, read(posted(out)));
  for (const more of [" far", " so", " good"]) {
    const p = out.at(-1);
    out[out.length - 1] = { ...p, first: p.first ?? p.seq, seq: p.seq + 1, at: p.at + 60, entry: { ...p.entry, text: p.entry.text + more } };
    const plain = read(posted(out));
    const now = keepTurns(was, read(posted(out)));
    assert.deepEqual(now, plain, "what it says is what was read");
    assert.notEqual(now, was);
    assert.equal(now.length, was.length);
    for (let i = 0; i < now.length - 1; i++) assert.equal(now[i], was[i], `turn ${i} kept`);
    const [a, b] = [was.at(-1), now.at(-1)];
    assert.notEqual(b, a, "the turn that streams is new");
    assert.equal(b.blocks[0], a.blocks[0], "its run of work kept");
    assert.notEqual(b.blocks[1], a.blocks[1], "its words new");
    was = now;
  }
});

test("a run of work that grows keeps the actions it had; one that returned is new", () => {
  const { out, put } = told(3);
  put({ turn: { mark: "started" } });
  put({ entry: { kind: "action", label: "Read x.ts", state: "done" } });
  put({ open: true, entry: { kind: "action", label: "cargo test", state: "running" } });
  const was = keepTurns(undefined, read(posted(out)));
  const run = out.at(-1);
  out[out.length - 1] = { ...run, seq: run.seq + 1, open: undefined, entry: { ...run.entry, state: "failed" } };
  put({ entry: { kind: "action", label: "Read y.ts", state: "done" } });
  const now = keepTurns(was, read(posted(out)));
  const [a, b] = [was.at(-1).blocks[0], now.at(-1).blocks[0]];
  assert.equal(b.items[0], a.items[0]);
  assert.notEqual(b.items[1], a.items[1]);
  assert.equal(b.items[1].state, "failed");
  assert.equal(b.items.length, 3);
});

test("older pieces read in before them, or the oldest let go of: the turns still there are the ones they were", () => {
  const { out } = told(12);
  const per = 7;
  const tail = keepTurns(undefined, read(posted(out.slice(per * 4))));
  const all = keepTurns(tail, read(posted(out)));
  assert.equal(all.length, 24);
  for (let i = 0; i < tail.length; i++) assert.equal(all[i + 8], tail[i], `turn ${i} kept as older ones come before it`);
  const cut = keepTurns(all, read(posted(out.slice(per * 4))));
  for (let i = 0; i < cut.length; i++) assert.equal(cut[i], tail[i], `turn ${i} kept as the oldest go`);
});

test("a background line laid over a turn changes that turn alone, and neither list given is changed", () => {
  const { out } = told(10);
  const turns = keepTurns(undefined, read(posted(out)));
  const before = structuredClone(turns);
  const job = (state) => [{ id: "job_1", label: "Run tests", command: "npm test", state, at: 4 * 7000 + 3500, ended: null, exit: null, log: null }];
  const was = keepTurns(turns, withBackground(turns, job("running")));
  assert.deepEqual(turns, before, "the turns read are as they were");
  assert.equal(was.filter((t, i) => t !== turns[i]).length, 1);
  assert.equal(keepTurns(was, withBackground(turns, job("running"))), was, "laid over again the same");
});

test("the same data: lists, objects, a key more or less, a hole and nothing told apart", () => {
  assert.ok(sameData({ a: [1, { b: "x" }], c: null }, { c: null, a: [1, { b: "x" }] }));
  assert.ok(sameData(NaN, NaN));
  for (const [a, b] of [
    [{ a: 1 }, { a: 1, b: undefined }],
    [{ a: undefined }, { b: undefined }],
    [[1, 2], [1]],
    [[], {}],
    [null, {}],
    [0, "0"],
    [undefined, null],
    [{ a: { b: 1 } }, { a: { b: 2 } }],
  ])
    assert.ok(!sameData(a, b) && !sameData(b, a), `${JSON.stringify(a)} and ${JSON.stringify(b)}`);
});

// --- Which of the thread's children is the last, said in an attribute (thread/paneMarks.ts) -------------------------------

const { lastMark } = await load("thread/paneMarks");
/** An element as far as this asks of it: its classes, its attributes, its children. */
const el = (cls, children = []) => ({
  attrs: {},
  classList: { contains: (c) => cls.split(" ").includes(c) },
  setAttribute(k, v) {
    this.attrs[k] = v;
  },
  removeAttribute(k) {
    delete this.attrs[k];
  },
  get lastElementChild() {
    children.forEach((c, i) => (c.previousElementSibling = children[i - 1] ?? null));
    return children.at(-1) ?? null;
  },
});

test("the list's last child but its screen reader's line is marked, and only it", () => {
  const [a, b, sr] = [el("ag"), el("ag"), el("sr")];
  lastMark(() => el("msgs", [a, b, sr])).mark();
  assert.equal(b.attrs["data-last"], "");
  assert.ok(!("data-last" in a.attrs) && !("data-last" in sr.attrs));
  lastMark(() => el("msgs", [sr])).mark();
  assert.ok(!("data-last" in sr.attrs));
  lastMark(() => undefined).mark();
});

test("the mark moves the moment it is asked to, to one child at a time, and is written only as it moves", () => {
  const [a, b, sr] = [el("ag"), el("me"), el("sr")];
  const drawn = [a, sr];
  const { mark } = lastMark(() => el("msgs", drawn));
  mark();
  assert.equal(a.attrs["data-last"], "");
  drawn.splice(1, 0, b);
  mark();
  assert.ok(!("data-last" in a.attrs), "gone from the last reply as the message under it is drawn");
  assert.equal(b.attrs["data-last"], "");
  b.setAttribute = a.setAttribute = () => assert.fail("written again with nothing moved");
  mark();
});

test("the thread moves the mark before it reads how the page is laid out: first thing as its turns, or its end, are drawn", () => {
  const thread = readFileSync(new URL("../src/thread/Thread.tsx", import.meta.url), "utf8");
  const virtual = readFileSync(new URL("../src/thread/virtual.ts", import.meta.url), "utf8");
  assert.match(thread, /\n    onDrawn: lastDrawn\.mark,\n/);
  assert.match(thread, /uploading\(\)\],\s*\(\) => \{\s*(?:\/\/[^\n]*\s*)*lastDrawn\.mark\(\);/, "before a message just sent is taken to the top");
  assert.match(virtual, /\(\) => \[span\(\), o\.items\(\)\] as const,\s*\(\[range, items\], previous\) => \{\s*o\.onDrawn\?\.\(\);/, "before the list holds the turn read");
});
