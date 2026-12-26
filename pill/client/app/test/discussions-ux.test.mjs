// The discussion as it is read: helpers laid out as one crew, a turn's work as counts, and where the member had read to.
// Pure rules, read as they are (thread/crew.ts, thread/reading.ts, thread/useClamp.ts, seen.ts).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { SYNC_FRAMES, load } from "./ts.mjs";

const C = await load("thread/crew", SYNC_FRAMES);
const R = await load("thread/reading", SYNC_FRAMES);
const K = await load("thread/useClamp");
const S = await load("seen", {
  "./sync": "const send = () => ({}), status = () => null, usePicks = () => () => ({ keys: [], picked: {} }), useRows = () => () => [];",
  "./ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
});
const source = (path) => readFileSync(new URL(`../src/${path}`, import.meta.url), "utf8");

const helper = (key) => ({ kind: "helper", key, thread: `thr_${key}`, state: "running", at: 1, end: 1 });
const text = (key) => ({ kind: "text", key, text: "Done.", open: false, at: 1, end: 1 });
const work = (key, items) => ({ kind: "work", key, items, from: 1, to: 2, open: false });
const act = (visibility) => ({ kind: "action", visibility });

test("helpers started one after another are one crew under the first one's key; words between them part it", () => {
  const laid = C.layCrews([work("w", []), helper("a"), helper("b"), text("t"), helper("c")]);
  assert.deepEqual(laid.map((b) => [b.kind, b.key, b.members?.length ?? null]), [["work", "w", null], ["crew", "a", 2], ["text", "t", null], ["crew", "c", 1]]);
});

test("a crew keeps its key as more join it, so its card is never drawn anew", () => {
  assert.equal(C.layCrews([helper("a")])[0].key, C.layCrews([helper("a"), helper("b")])[0].key);
});

const standing = { helper: (h) => h.state, agent: (x) => x.state ?? "done" };
const visible = (items) => items.filter((i) => i.visibility !== "internal" && i.kind === "action").length;

test("a receipt counts what rests folded, a token each, plumbing left out and no failure said", () => {
  const blocks = C.layCrews([work("w", [act(), act(), act("internal")]), helper("a"), helper("b"), { kind: "agent", key: "g" }, { kind: "consult", key: "k" }, { kind: "peer_ask", key: "q" }, text("t"), { kind: "changes", key: "c", summary: "Changed 3 files" }]);
  assert.deepEqual(C.receiptOf(blocks, visible), ["2 steps", "2 helpers", "1 sub-agent", "1 second opinion", "1 question", "3 files"]);
  assert.deepEqual(C.receiptOf([text("t")], visible), []);
  assert.deepEqual(C.receiptOf([work("w", [{ ...act(), state: "failed" }])], visible), ["1 step"], "a failed step is counted, never called failed");
});

test("an answer from another thread that came late folds as its question does, and is counted, alone too", () => {
  const late = { kind: "peer_answer", key: "l" };
  assert.equal(C.restsFolded(late, standing), true);
  assert.deepEqual(C.receiptOf([late], visible), ["1 late answer"]);
  assert.deepEqual(C.receiptOf([work("w", [act()]), { kind: "peer_ask", key: "q" }, late, { ...late, key: "l2" }], visible), ["1 step", "1 question", "2 late answers"]);
});

test("every kind of work that folds is counted: none goes without a word", () => {
  const one = { work: work("k", [act()]), crew: C.layCrews([helper("a")])[0], changes: { kind: "changes", key: "k", summary: "Changed 1 file" } };
  const kinds = [...source("thread/crew.ts").match(/const WORK_KINDS[^\n]*new Set\(\[([^\]]+)\]\)/)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(kinds.length >= 8, kinds.join());
  // A helper is counted in its crew; a tool call in the background is told by its own step, which started it.
  for (const kind of kinds) if (kind !== "helper" && kind !== "background") assert.equal(C.receiptOf([one[kind] ?? { kind, key: "k" }], visible).length, 1, `${kind} is counted`);
});

test("with answers only, work that is over rests folded; what runs, waits or failed stays, and so does all that is said or asked", () => {
  const rests = (b) => C.restsFolded(b, standing);
  const crew = (...states) => C.layCrews(states.map((state, n) => ({ ...helper(`h${n}`), state })))[0];
  assert.equal(rests(crew("done", "done")), true);
  for (const live of ["running", "queued", "stuck", "failed"]) assert.equal(rests(crew("done", live)), false, `a crew with one ${live}`);
  assert.equal(rests(work("w", [act(), { ...act(), state: "failed" }])), true, "a failed step is the run's own to tell once opened");
  assert.equal(rests(work("w", [{ ...act(), state: "running" }])), false);
  assert.equal(rests({ kind: "agent", key: "g" }), true);
  assert.equal(rests({ kind: "agent", key: "g", state: "failed" }), false);
  assert.equal(rests({ kind: "agent", key: "g", background: true }), false, "one that works on past its turn");
  for (const [state, folded] of [["done", true], ["running", false], ["failed", false], ["timed_out", false], ["paused", false]]) assert.equal(rests({ kind: "consult", key: "k", state }), folded, `a second opinion ${state}`);
  for (const [state, folded] of [["answered", true], ["ended", true], ["waiting", false], ["sent", false], ["timed_out", false]]) assert.equal(rests({ kind: "peer_ask", key: "q", state }), folded, `a question ${state}`);
  for (const [state, folded] of [["done", true], ["stopped", true], ["queued", false], ["running", false], ["failed", false]]) assert.equal(rests({ kind: "background", key: "b", state }), folded, `a tool call in the background ${state}`);
  for (const kind of ["text", "ask", "integration_request", "integration_suggest", "discussion", "note", "compaction"]) assert.equal(rests({ kind, key: "x", state: "done" }), false, `${kind} always shows`);
});

const ME = "mem_me";
const me = (key, at, member = ME) => ({ kind: "me", key, text: "Q", at, from: { kind: "member", member }, mentions: [] });
const ag = (key, at, end) => ({ kind: "ag", key, at, end, blocks: [], live: false });
const T = 1_000_000;

test("the seam stands before the first reply that came after the thread was last read, and counts the replies under it", () => {
  const turns = [me("1", T), ag("2", T, T + 10_000), ag("3", T + 60_000, T + 90_000), ag("4", T + 120_000, T + 150_000)];
  assert.deepEqual(R.seamOf(turns, T + 10_000, ME), { key: "3", count: 2, at: T + 10_000, wrote: T });
  assert.deepEqual(R.seamOf(turns, T + 91_000, ME), { key: "4", count: 1, at: T + 91_000, wrote: T });
  assert.equal(R.seamOf(turns, T + 150_000, ME), null, "all read");
  assert.equal(R.seamOf(turns, 0, ME), null, "never read: a seam over all of it says nothing");
  assert.equal(R.seamOf([ag("1", T, T + 10_000), ag("2", T, T + 20_000)], T - 50_000, ME), null, "nothing of it was read before");
});

test("what the member wrote on another device they had read up to; another member's message is new with the reply to it", () => {
  const asked = (by) => [me("1", T), ag("2", T, T + 10_000), me("3", T + 60_000, by), ag("4", T + 60_000, T + 90_000)];
  assert.deepEqual(R.seamOf(asked(ME), T + 11_000, ME), { key: "4", count: 1, at: T + 11_000, wrote: T + 60_000 }, "under their own message");
  assert.deepEqual(R.seamOf(asked("mem_bea"), T + 11_000, ME), { key: "3", count: 1, at: T + 11_000, wrote: T }, "over hers");
  assert.equal(R.seamOf([...asked(ME), me("5", T + 95_000)], T + 11_000, ME), null, "they wrote after the last reply: nothing is new");
});

test("the seam goes once the member writes, on any device, and for nobody else's message", () => {
  const turns = [me("1", T), ag("2", T, T + 10_000), ag("3", T + 60_000, T + 90_000)];
  const seam = R.seamOf(turns, T + 10_000, ME);
  assert.equal(R.wroteSince(turns, seam, ME), false);
  assert.equal(R.wroteSince([...turns, ag("4", T + 95_000, T + 99_000)], seam, ME), false, "more replies leave it where it is");
  assert.equal(R.wroteSince([...turns, me("5", T + 100_000, "mem_bea")], seam, ME), false);
  assert.equal(R.wroteSince([...turns, me("5", T + 100_000)], seam, ME), true);
});

test("more is new than the window holds: a least count and no place, until older turns bring the first new one in", () => {
  // What is held begins inside the new replies: read up to T, nothing held of it was read.
  const held = [ag("5", T + 50_000, T + 55_000), ag("6", T + 60_000, T + 65_000), ag("7", T + 70_000, T + 75_000)];
  const cut = R.seamOf(held, T, ME, true);
  assert.deepEqual([cut.count, cut.at, cut.cut], [3, T, T + 70_000]);
  assert.equal(R.withSeam(held, cut), held, "drawn nowhere: its place is not held");
  assert.equal(R.seamOf(held, T, ME, false), null, "the thread's start is held: all of it is new");
  assert.equal(R.seamOf(held, 0, ME, true), null, "never read, however much more there is");

  // Nothing new held yet, and a reply that came meanwhile: the same seam, never counted up under the reader's eyes.
  const later = ag("8", T + 80_000, T + 85_000);
  assert.equal(R.retakeSeam([...held, later], cut, ME, true), cut);
  // Older ones, still all new: more of them, still no place.
  const more = [ag("4", T + 40_000, T + 45_000), ...held, later];
  const further = R.retakeSeam(more, cut, ME, true);
  assert.deepEqual([further.count, further.cut], [4, T + 70_000]);
  // The window cut back meanwhile: the least there is never falls.
  assert.equal(R.retakeSeam(held.slice(1), further, ME, true).count, 4);
  // The one they had read comes in, and an older message of their own: it stands after it, and is no answer of theirs.
  const all = [me("1", T - 20_000), ag("2", T - 20_000, T), ag("3", T + 30_000, T + 35_000), ...more];
  assert.equal(R.wroteSince(all, further, ME), false);
  const placed = R.retakeSeam(all, further, ME, true);
  assert.deepEqual([placed.key, placed.count, placed.at, placed.cut], ["3", 5, T, undefined]);
  assert.equal(R.withSeam(all, placed)[2].kind, "fresh");
  assert.equal(R.wroteSince([...all, me("9", T + 90_000)], placed, ME), true, "their next message is one");
  assert.equal(R.retakeSeam(more, cut, ME, false), null, "at the thread's start, all of it new");
  assert.equal(R.retakeSeam(all, placed, ME, true), placed, "in its place it is left alone");
});

test("a seam stands as an older message of the member's own is read in", () => {
  const held = [ag("2", T, T + 10_000), ag("3", T + 60_000, T + 90_000)];
  const seam = R.seamOf(held, T + 10_000, ME, true);
  assert.equal(seam.key, "3");
  assert.equal(R.wroteSince([me("1", T - 5_000), ...held], seam, ME), false);
});

test("a cut is worth it past three of the box's own lines, whatever their height", () => {
  for (const line of [20, 22, 24]) {
    assert.equal(K.tooFewToCut(3 * line, line), true, `three lines of ${line}px are drawn`);
    assert.equal(K.tooFewToCut(4 * line, line), false, `four of ${line}px are cut`);
    assert.equal(K.tooFewToCut(0, line), false, "nothing hidden is no cut");
  }
  assert.equal(K.lineOf({ lineHeight: "22px", fontSize: "14px" }), 22);
  assert.equal(K.lineOf({ lineHeight: "normal", fontSize: "16px" }), 20);
});

test("every box useClamp cuts has a rule that lifts the cut when too little is hidden", () => {
  assert.match(source("design/inline-composer.css"), /\.cte blockquote p\[data-clamp\]\[data-whole\]\{[^}]*line-clamp:none/);
  const css = source("thread/discussions.css");
  assert.match(css, /:is\(\.cns-a,\.xq,\.xa-b\)\[data-clamp\]\[data-whole\]\{max-height:none\}/);
  assert.match(css, /\.cns-q\[data-clamp\]\[data-whole\]\{-webkit-line-clamp:none\}/);
});

test("the docked question lies under every preview layer, and lets go of the pointer only where a finger is the main one", () => {
  const css = source("thread/discussions.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const dock = Number(/\.rdk\{[^}]*z-index:(\d+)/.exec(css)[1]);
  const preview = [...source("thread/cua-preview.css").matchAll(/^\.cua-(?:pv\[data-form="tile"\](?:\[data-moved\])?|big)\{[^}]*z-index:(\d+)/gm)].map((m) => Number(m[1]));
  assert.equal(preview.length, 3, `the Tile, the Tile moved and the enlarged view: ${preview.join()}`);
  for (const z of preview) assert.ok(dock < z, `the dock at ${dock}, a preview at ${z}`);
  assert.match(css, /@media \(pointer:coarse\)\{\.rdk \.rdk-q\{pointer-events:none\}\}/);
  assert.doesNotMatch(css, /any-pointer/);
});

// ------------------------------------------------------------------------------------------- what the hub is told

test("a hub's mark this device told says no more than what it had read then, however late the hub heard it", () => {
  const own = { rev: 100, at: 1_000 };
  assert.equal(S.markedAt({ at: 1_400, rev: 100 }, own), 1_000, "its own, stamped late: a reply at 1200 is still new");
  assert.equal(S.markedAt({ at: 900, rev: 90 }, own), 900, "an older mark, as it is");
  assert.equal(S.markedAt({ at: 1_400, rev: 101 }, own), 1_400, "further than it told: another device read it");
  assert.equal(S.markedAt({ at: 1_400, rev: 100 }, undefined), 1_400, "told nothing from here");
  const picks = { keys: ["mem_1:thread:thr_A", "mem_1:thread:thr_B"], picked: { "mem_1:thread:thr_A": { at: 1_400, seen_rev: 100 }, "mem_1:thread:thr_B": { at: 1_500, seen_rev: 7 } } };
  assert.deepEqual([...S.hubSeenAt(picks, (id, mark) => S.markedAt(mark, id === "thr_A" ? own : undefined))], [["thr_A", 1_000], ["thr_B", 1_500]]);
});

test("a thread opened and left before the hub's marks are in is told once they are, as far as it was read then", () => {
  const said = [];
  let rev = 0;
  const teller = S.readTeller((id, then) => said.push([id, then.rev]), (id) => said.push(["telling", id]), () => ({ rev, at: rev }));
  const step = (at, f) => ((rev = at), f(), said.splice(0));
  assert.deepEqual(step(10, () => teller.front(false, "a")), [], "nothing is told before");
  assert.deepEqual(step(11, () => teller.front(false, "b")), []);
  assert.deepEqual(step(12, () => teller.front(false, null)), []);
  assert.deepEqual(step(13, () => teller.front(false, "c")), []);
  assert.deepEqual(step(20, () => teller.front(true, "c")), [["a", 11], ["b", 12], ["telling", "c"], ["c", 20]], "each as it was left; the one on screen now");
  assert.deepEqual(step(21, () => teller.front(true, "a")), [["telling", "a"], ["c", 21], ["a", 21]]);
  assert.deepEqual(step(22, () => teller.away(true)), [["telling", null], ["a", 22]]);
  assert.deepEqual(step(23, () => teller.away(false)), [["telling", "a"]]);
  // Left in the same moment the marks come in; and one opened again since is told as what it is, on screen.
  const other = S.readTeller((id, then) => said.push([id, then.rev]), () => {}, () => ({ rev, at: rev }));
  step(30, () => other.front(false, "a"));
  step(31, () => other.front(false, "b"));
  assert.deepEqual(step(32, () => other.front(true, "a")), [["b", 32], ["a", 32]]);
});

test("a window left open is read up to what stood in it", () => {
  assert.equal(R.readAsLeft([me("1", T), ag("2", T, T + 10_000)]), T + 10_000);
  assert.equal(R.readAsLeft([]), 0);
});

test("the seam is laid in as a turn of its own, once, and nowhere when its turn is not read in", () => {
  const turns = [me("1", T), ag("2", T, T + 1)];
  assert.deepEqual(R.withSeam(turns, { key: "2", count: 1, at: T }).map((t) => t.kind), ["me", "fresh", "ag"]);
  assert.equal(R.withSeam(turns, { key: "9", count: 1, at: T }), turns);
  assert.equal(R.withSeam(turns, null), turns);
});

test("the head draws the way to new replies once", () => {
  const thread = readFileSync(new URL("../src/thread/Thread.tsx", import.meta.url), "utf8");
  assert.equal(thread.match(/class="th-new num"/g)?.length, 1);
});
