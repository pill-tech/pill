// The long lists' window (which rows are drawn), the sidebar's grouping and
// marks from a list snapshot, and the plain words for refusals, with no page;
// then the windowed lists in a headless Chrome, at desktop and phone widths.

import { test } from "node:test";
import assert from "node:assert/strict";
import { SYNC_FRAMES, load } from "./ts.mjs";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMorePages, openApp } from "./browser.mjs";

const { windowOf, windowAt, offsetsOf, rowAt, spanOf, anchorShift, focusAnchorShift, movedItself, swappedDown, listTopBy } = await load("shell/windowing");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const { groupThreads, isStuck, isWaiting, jobWaiters, splitSidebarThreads, splitWaiting, splitWorking, threadMark } = await load("shell/grouping");
const { editRefusal, stopsRefusal } = await load("shell/refusals");
const { ownMessage } = await load("thread/blocks", SYNC_FRAMES);

test("a list of ten thousand draws only the rows in view and a margin", () => {
  const w = windowOf({ count: 10_000, rowHeight: 30, margin: 12, first: 40, listTop: 0, viewTop: 3_000, viewHeight: 600 });
  assert.equal(w.start, 100 - 12);
  assert.equal(w.end, 120 + 12);
  assert.ok(w.end - w.start < 60, `${w.end - w.start} rows drawn`);
});

test("before layout (or hidden) a window draws the first rows only", () => {
  assert.deepEqual(windowOf({ count: 10_000, rowHeight: 30, margin: 12, first: 40, listTop: 0, viewTop: 0, viewHeight: 0 }), { start: 0, end: 40 });
  assert.deepEqual(windowOf({ count: 0, rowHeight: 30, margin: 12, first: 40, listTop: 0, viewTop: 0, viewHeight: 600 }), { start: 0, end: 0 });
});

test("scrolled past the end, the last rows stay drawn", () => {
  const w = windowOf({ count: 100, rowHeight: 30, margin: 5, first: 40, listTop: 0, viewTop: 99_000, viewHeight: 600 });
  assert.ok(w.end === 100 && w.start < w.end);
});

test("rows of two heights: each row's own height places the window, never the first row's times all", () => {
  // 100 rows, every third one on two lines (52 with its gap), the rest on one (32).
  const keys = Array.from({ length: 100 }, (_, i) => `k${i}`);
  const sizes = new Map(keys.map((k, i) => [k, i % 3 === 0 ? 52 : 32]));
  const off = offsetsOf(keys, sizes, 32);
  assert.equal(off.length, 101);
  assert.equal(off[3], 52 + 32 + 32);
  assert.equal(off[100], 34 * 52 + 66 * 32);
  assert.equal(rowAt(off, 0), 0);
  assert.equal(rowAt(off, 51.9), 0);
  assert.equal(rowAt(off, 52), 1);
  assert.equal(rowAt(off, 1e9), 99);
  // Scrolled down the list in small steps: the window's first row only ever moves down, by at most a step's rows.
  let last = -1;
  for (let top = 0; top < off[100]; top += 7) {
    const w = windowAt({ offsets: off, margin: 4, first: 40, listTop: 0, viewTop: top, viewHeight: 300 });
    assert.ok(w.start >= last, `at ${top}: ${w.start} after ${last}`);
    assert.ok(off[w.start] <= Math.max(0, top - 4 * 32) + 0.01 || w.start === 0, `rows above the view drawn at ${top}`);
    assert.ok(off[w.end] >= Math.min(off[100], top + 300), `rows to the view's bottom drawn at ${top}`);
    last = w.start;
  }
  // A row never measured is guessed; one measured is its own height.
  const some = offsetsOf(["a", "b", "c"], new Map([["b", 60]]), 30);
  assert.deepEqual([...some], [0, 30, 90, 120]);
});

test("a spacer is as tall as the rows it stands for, less the one gap after it", () => {
  const off = offsetsOf(["a", "b", "c", "d"], new Map([["a", 34], ["b", 54], ["c", 34], ["d", 54]]), 34);
  assert.equal(spanOf(off, 0, 2, 2), 34 + 54 - 2);
  assert.equal(spanOf(off, 1, 4, 2), 54 + 34 + 54 - 2);
  assert.equal(spanOf(off, 2, 2, 2), 0);
});

test("the row read at the top stays put as rows above it are measured, and only then", () => {
  // Rows above grew by 20 (a guessed row found to be on two lines): scrolled by as much.
  assert.equal(anchorShift({ index: 40, offset: 1360, scrollTop: 900 }, { index: 40, offset: 1380 }), 20);
  assert.equal(anchorShift({ index: 40, offset: 1380, scrollTop: 900 }, { index: 40, offset: 1360 }), -20);
  // Under half a pixel, nothing; at the very top, nothing (read from its start, it stays at its start).
  assert.equal(anchorShift({ index: 40, offset: 1360, scrollTop: 900 }, { index: 40, offset: 1360.3 }), 0);
  assert.equal(anchorShift({ index: 0, offset: 0, scrollTop: 0 }, { index: 0, offset: 20 }), 0);
  // The row moved to another place (the list reordered), or is gone: the reader is not taken with it.
  assert.equal(anchorShift({ index: 40, offset: 1360, scrollTop: 900 }, { index: 3, offset: 100 }), 0);
  assert.equal(anchorShift({ index: 40, offset: 1360, scrollTop: 900 }, null), 0);
  assert.equal(anchorShift(null, { index: 40, offset: 1360 }), 0);
});

test("a focused row in view is held as rows above it come, go or jump over it, and never otherwise", () => {
  const keys = ["a", "b", "c", "d", "e", "f"];
  const was = { key: "d", keys, offset: 332, scrollTop: 171, inView: true };
  // A thread from below it jumps to the list's top; a new one comes in there; one above it goes.
  assert.equal(focusAnchorShift(was, { keys: ["f", "a", "b", "c", "d", "e"], offset: 376 }), 44);
  assert.equal(focusAnchorShift(was, { keys: ["new", ...keys], offset: 376 }), 44);
  assert.equal(focusAnchorShift(was, { keys: ["a", "c", "d", "e", "f"], offset: 288 }), -44);
  // A folded list: one comes in at the top and the last row drawn goes, in the same change.
  assert.equal(focusAnchorShift(was, { keys: ["new", "a", "b", "c", "d", "e"], offset: 376 }), 44);
  // Several at once, and rows above it that only changed height.
  assert.equal(focusAnchorShift(was, { keys: ["f", "e", "a", "b", "c", "d"], offset: 420 }), 88);
  assert.equal(focusAnchorShift(was, { keys, offset: 352 }), 20);
  // The row right under it jumps over it, to under the pinned ones: one pinned, then three. Two that do, with none pinned.
  const first = { ...was, key: "f", offset: 132 };
  assert.equal(focusAnchorShift({ ...first, keys: ["P", "f", "x"] }, { keys: ["P", "x", "f"], offset: 176 }), 44);
  assert.equal(focusAnchorShift({ ...first, keys: ["P", "Q", "R", "f", "x"] }, { keys: ["P", "Q", "R", "x", "f"], offset: 176 }), 44);
  assert.equal(focusAnchorShift({ ...first, keys: ["f", "x", "y"] }, { keys: ["y", "x", "f"], offset: 220 }), 88);
  // It jumps over the one above it itself, to under the pinned: not followed.
  assert.equal(focusAnchorShift({ ...first, keys: ["P", "x", "f"] }, { keys: ["P", "f", "x"], offset: 88 }), 0);
  // At the very top, out of view, or under half a pixel: nothing.
  const up = { keys: ["f", "a", "b", "c", "d", "e"], offset: 376 };
  assert.equal(focusAnchorShift({ ...was, scrollTop: 0 }, up), 0);
  assert.equal(focusAnchorShift({ ...was, inView: false }, up), 0);
  assert.equal(focusAnchorShift(was, { keys: up.keys, offset: 332.4 }), 0);
  // The focused row itself jumped to the top, or is gone: never followed.
  assert.equal(focusAnchorShift(was, { keys: ["d", "a", "b", "c", "e", "f"], offset: 200 }), 0);
  assert.equal(focusAnchorShift(was, { keys: ["a", "b", "c", "e", "f"], offset: 200 }), 0);
  assert.equal(focusAnchorShift(was, null), 0);
  assert.equal(focusAnchorShift(null, up), 0);
});

test("which row moved is read from the two orders: the fewest that can have", () => {
  const was = ["a", "b", "c", "d", "e"];
  assert.equal(movedItself("c", was, ["a", "b", "c", "d", "e"]), false);
  assert.equal(movedItself("c", was, ["e", "a", "b", "c", "d"]), false, "one jumped over it");
  assert.equal(movedItself("c", was, ["b", "c", "a", "d", "e"]), false, "one above it went below");
  assert.equal(movedItself("c", was, ["c", "a", "b", "d", "e"]), true, "it jumped to the top");
  assert.equal(movedItself("c", was, ["a", "b", "d", "e", "c"]), true, "it went to the end");
  assert.equal(movedItself("c", was, ["c", "new", "a", "b", "d", "e"]), true, "it jumped as another came");
  // Neighbours swapped say neither: the one now above moved, wherever in the list they are.
  assert.equal(movedItself("c", was, ["a", "c", "b", "d", "e"]), true);
  assert.equal(movedItself("c", was, ["a", "b", "d", "c", "e"]), false);
  assert.equal(movedItself("a", was, ["b", "a", "c", "d", "e"]), false);
  assert.equal(movedItself("f", ["P", "f", "x"], ["P", "x", "f"]), false, "the first under a pinned one, another put over it");
  assert.equal(movedItself("f", ["P", "Q", "R", "f", "x"], ["P", "Q", "R", "x", "f"]), false, "under three pinned ones");
  assert.equal(movedItself("f", ["f", "x", "y"], ["y", "x", "f"]), false, "two put over it");
  assert.equal(movedItself("f", ["P", "x", "f"], ["P", "f", "x"]), true, "put over the one above it");
  assert.equal(movedItself("gone", was, was.slice(1)), true);
});

test("a row put one place down is told from one pushed down any other way", () => {
  const was = ["a", "b", "c", "d"];
  assert.equal(swappedDown("b", was, ["a", "c", "b", "d"]), true);
  assert.equal(swappedDown("b", was, was), false);
  assert.equal(swappedDown("b", was, ["d", "a", "b", "c"]), false, "one from further down put over it");
  assert.equal(swappedDown("b", was, ["new", ...was]), false);
  assert.equal(swappedDown("b", was, ["b", "a", "c", "d"]), false, "moved up");
  assert.equal(swappedDown("d", was, ["a", "b", "c"]), false, "the last, gone");
  assert.equal(swappedDown("gone", was, ["b", "a", "c", "d"]), false);
});

test("every height measured again at another width: the window is placed by the row read, not by heights no longer true", () => {
  // As a list of 102 was laid out narrow, every name on two lines (52 each), row 40 read 6 below the view's top; made
  // wider, the names fit on one (32): measured, but not laid out yet.
  const keys = Array.from({ length: 102 }, (_, i) => `k${i}`);
  const narrow = offsetsOf(keys, new Map(), 52);
  const wide = offsetsOf(keys, new Map(), 32);
  const read = { index: 39, top: 6 };
  const listTop = read.top - narrow[read.index];
  const view = { offsets: wide, margin: 12, first: 40, viewTop: 0, viewHeight: 798 };
  // By the list's own top, still that of the old heights, the row read is not even drawn.
  assert.ok(windowAt({ ...view, listTop }).start > read.index);
  const by = listTopBy(wide, read, { listTop, scrollTop: 2664 });
  assert.equal(by + wide[read.index], read.top, "the row read where it is on screen");
  const w = windowAt({ ...view, listTop: by });
  assert.ok(w.start <= read.index - 12 && w.end > read.index, `${w.start}-${w.end} around ${read.index}`);
  // Narrower again, the other way.
  const back = windowAt({ ...view, offsets: narrow, listTop: listTopBy(narrow, read, { listTop: by, scrollTop: 2000 }) });
  assert.ok(back.start <= read.index - 12 && back.end > read.index, `${back.start}-${back.end} around ${read.index}`);
  // Heights laid out as they are known: the list's own top either way.
  assert.equal(listTopBy(narrow, read, { listTop, scrollTop: 2664 }), listTop);
  // No row in view, one no longer in the list, or the scroller at its very top: the list's own top.
  assert.equal(listTopBy(wide, null, { listTop, scrollTop: 2664 }), listTop);
  assert.equal(listTopBy(wide, { index: 102, top: 6 }, { listTop, scrollTop: 2664 }), listTop);
  assert.equal(listTopBy(wide, { index: 0, top: 40 }, { listTop: 38, scrollTop: 0 }), 38);
});

test("threads group by state and snooze alone, in the list's order, snoozed soonest first", () => {
  const at = 1_000;
  const keys = ["a", "b", "c", "d", "e", "f"];
  const picked = {
    a: { state: "warm" },
    b: { state: "archived" },
    c: { state: "asleep", snoozed_until: 5_000 },
    d: { state: "running", snoozed_until: 500 },
    e: { state: "asleep", snoozed_until: 2_000 },
    f: { state: "warm" },
  };
  const g = groupThreads(keys, picked, at, new Set(["f"]));
  assert.deepEqual(g.active, ["a", "d"]);
  assert.deepEqual(g.snoozed, [{ key: "e", until: 2_000 }, { key: "c", until: 5_000 }]);
  assert.deepEqual(g.settled, ["b"]);
});

test("working threads fold away unless pinned: a turn running now, not one queued for a slot", () => {
  const picked = {
    run: { state: "running" },
    warmTurn: { state: "warm", turn: "trn_1" },
    pinRun: { state: "running", pinned: true },
    pinTurn: { state: "warm", turn: "trn_2", pinned: true },
    queued: { state: "queued" },
    queuedTurn: { state: "queued", turn: "trn_3" },
    warm: { state: "warm" },
    asleep: { state: "asleep" },
    parked: { state: "parked" },
    unpinned: { state: "running", pinned: false },
  };
  const keys = ["warm", "run", "pinRun", "queued", "warmTurn", "asleep", "pinTurn", "queuedTurn", "parked", "unpinned", "gone"];
  const { rest, working } = splitWorking(keys, picked);
  assert.deepEqual(working, ["run", "warmTurn", "unpinned"], "in the list's order");
  assert.deepEqual(rest, ["warm", "pinRun", "queued", "asleep", "pinTurn", "queuedTurn", "parked", "gone"], "in the list's order");
  assert.deepEqual(splitWorking([], picked), { rest: [], working: [] });
});

test("a thread judged stuck is read from a list snapshot's dotted path or from a whole row", () => {
  assert.equal(isStuck({ state: "running", "quiet.stuck_at": 5 }), true, "a snapshot (usePicks)");
  assert.equal(isStuck({ state: "running", quiet: { stuck_at: 5 } }), true, "a whole row");
  assert.equal(isStuck({ state: "running", quiet: { stuck_at: null } }), false);
  assert.equal(isStuck({ state: "running", quiet: null }), false);
  assert.equal(isStuck({ state: "running" }), false);
});

test("what waits on the member stays in the list while it works: stuck, or named in keep (needs you, a draft, a rename)", () => {
  const picked = {
    run: { state: "running" },
    stuckDotted: { state: "running", "quiet.stuck_at": 5 },
    stuckRow: { state: "warm", turn: "trn_1", quiet: { stuck_at: 5 } },
    needs: { state: "running" },
    drafted: { state: "warm", turn: "trn_2" },
    renamed: { state: "running" },
    idleKept: { state: "warm" },
  };
  const keys = ["run", "stuckDotted", "stuckRow", "needs", "drafted", "renamed", "idleKept"];
  const { rest, working } = splitWorking(keys, picked, new Set(["needs", "drafted", "renamed", "idleKept"]));
  assert.deepEqual(working, ["run"]);
  assert.deepEqual(rest, ["stuckDotted", "stuckRow", "needs", "drafted", "renamed", "idleKept"], "in the list's order");
  // No keep: only the stuck stay.
  assert.deepEqual(splitWorking(keys, picked).working, ["run", "needs", "drafted", "renamed"]);
  assert.deepEqual(splitWorking(keys, picked, new Set()).working, ["run", "needs", "drafted", "renamed"]);
});

test("settled and snoozed come before working: groupThreads first, then splitWorking on those in play", () => {
  const at = 1_000;
  const picked = {
    a: { state: "running" },
    b: { state: "archived", turn: "trn_1" },
    c: { state: "running", snoozed_until: 5_000 },
    d: { state: "warm" },
    e: { state: "warm", turn: "trn_2", snoozed_until: 500 },
  };
  const g = groupThreads(Object.keys(picked), picked, at);
  assert.deepEqual(g.active, ["a", "d", "e"], "every thread in play, working ones too, in member order (Home's pane)");
  assert.deepEqual(g.settled, ["b"]);
  assert.deepEqual(g.snoozed, [{ key: "c", until: 5_000 }]);
  const { rest, working } = splitWorking(g.active, picked);
  assert.deepEqual(rest, ["d"]);
  assert.deepEqual(working, ["a", "e"], "a snooze already past is in play again, and working");
});

test("waiting in the background: its harness's work, its helpers, a job that wakes it, a wake set for it", () => {
  const none = new Set();
  assert.equal(isWaiting({ state: "asleep" }, "a"), false, "at rest, waiting on nothing");
  assert.equal(isWaiting({ state: "warm", holds_work: true }, "a"), true, "background commands, tool calls or agents");
  assert.equal(isWaiting({ state: "asleep", waiting_on: { thread: "thr_b", question: "?", until: 5 } }, "a"), false, "a peer's answer is waited on only while a turn runs");
  assert.equal(isWaiting({ state: "asleep", waits_on_helpers: ["thr_h"] }, "a"), true, "helpers it handed work to");
  assert.equal(isWaiting({ state: "asleep", waits_on_helpers: [] }, "a"), false, "no helper listed");
  assert.equal(isWaiting({ state: "parked", helper_wait_indefinite: true }, "a"), true, "its helpers, with no end");
  assert.equal(isWaiting({ state: "asleep", holds_work: false, waiting_on: null, helper_wait_indefinite: false }, "a"), false);
  assert.equal(isWaiting({ state: "asleep" }, "a", new Set(["a"]), none), true, "a job of it that wakes it when it ends");
  assert.equal(isWaiting({ state: "asleep" }, "a", none, new Set(["a"])), true, "a wake set for it");
  assert.equal(isWaiting({ state: "asleep" }, "a", new Set(["b"]), new Set(["b"])), false, "another thread's job and wake");
});

test("Waiting takes what waits in the background, never what runs, is queued, pinned, stuck or kept for the member", () => {
  const picked = {
    ready: { state: "asleep" },
    work: { state: "warm", holds_work: true },
    helpers: { state: "parked", waits_on_helpers: ["thr_h"] },
    forever: { state: "parked", helper_wait_indefinite: true },
    job: { state: "asleep" },
    wake: { state: "asleep" },
    running: { state: "running", holds_work: true },
    turning: { state: "warm", turn: "trn_1", waits_on_helpers: ["thr_h"] },
    queued: { state: "queued", waits_on_helpers: ["thr_h"] },
    pinned: { state: "asleep", holds_work: true, pinned: true },
    stuck: { state: "warm", holds_work: true, "quiet.stuck_at": 5 },
    kept: { state: "asleep", holds_work: true },
  };
  const keys = [...Object.keys(picked), "gone"];
  const jobs = new Set(["job", "ready_other"]);
  const wakes = new Set(["wake"]);
  const { rest, waiting } = splitWaiting(keys, picked, new Set(["kept"]), jobs, wakes);
  assert.deepEqual(waiting, ["work", "helpers", "forever", "job", "wake"], "in the list's order");
  assert.deepEqual(rest, ["ready", "running", "turning", "queued", "pinned", "stuck", "kept", "gone"], "in the list's order");
  assert.deepEqual(splitWaiting([], picked), { rest: [], waiting: [] });
  // No jobs nor wakes read (Waiting off reads none): only what the rows say.
  assert.deepEqual(splitWaiting(keys, picked).waiting, ["work", "helpers", "forever", "kept"]);
});

test("Working first, then Waiting on what is left: a running thread holding work is Working, never Waiting", () => {
  const picked = {
    a: { state: "running", holds_work: true },
    b: { state: "asleep", waits_on_helpers: ["thr_h"] },
    c: { state: "warm" },
  };
  const w = splitWorking(Object.keys(picked), picked);
  const v = splitWaiting(w.rest, picked);
  assert.deepEqual([w.working, v.waiting, v.rest], [["a"], ["b"], ["c"]]);
  // Working off: a running thread stays in the list, still never Waiting.
  assert.deepEqual(splitWaiting(Object.keys(picked), picked), { rest: ["a", "c"], waiting: ["b"] });
});

test("a job's end wakes its notify_thread, not the thread it runs for; a row from before it names only its thread", () => {
  // A Hive's job on a thread under it: the Hive waits, the host thread is ready.
  assert.deepEqual([...jobWaiters([{ thread: "thr_host", notify_thread: "thr_hive" }])], ["thr_hive"]);
  assert.deepEqual([...jobWaiters([{ thread: "thr_old" }])], ["thr_old"], "an older row: its thread");
  assert.deepEqual([...jobWaiters([{ notify_thread: null, thread: "thr_a" }, {}])], ["thr_a"]);
  const picked = { thr_host: { state: "asleep" }, thr_hive: { state: "asleep" } };
  const { rest, waiting } = splitWaiting(["thr_host", "thr_hive"], picked, undefined, jobWaiters([{ thread: "thr_host", notify_thread: "thr_hive" }]));
  assert.deepEqual([rest, waiting], [["thr_host"], ["thr_hive"]], "the host thread stays in the list, the one its end wakes is Waiting");
});

test("a row being renamed never leaves for a fold mid-rename: from the list, Working to Waiting, Waiting to Working, or in place", () => {
  const on = { working: true, waiting: true };
  const none = new Set();
  const split = (picked, prev, editing = "r") => splitSidebarThreads(Object.keys(picked), picked, on, none, editing, prev);
  // Renamed in the list while it starts running or waiting: it stays in the list.
  assert.deepEqual(split({ r: { state: "running" } }, { rest: ["r"], working: [], waiting: [] }), { rest: ["r"], working: [], waiting: [] });
  assert.deepEqual(split({ r: { state: "asleep", holds_work: true } }, { rest: ["r"], working: [], waiting: [] }), { rest: ["r"], working: [], waiting: [] });
  // Renamed in Working, its turn ends holding work: never into Waiting (closed, new, undrawn), but the list.
  assert.deepEqual(split({ r: { state: "warm", holds_work: true } }, { rest: [], working: ["r"], waiting: [] }), { rest: ["r"], working: [], waiting: [] });
  // Renamed in Waiting, a turn starts: never into Working, but the list.
  assert.deepEqual(split({ r: { state: "running", holds_work: true } }, { rest: [], working: [], waiting: ["r"] }), { rest: ["r"], working: [], waiting: [] });
  // Renamed in place, still belonging there: it stays in its fold.
  assert.deepEqual(split({ r: { state: "running" } }, { rest: [], working: ["r"], waiting: [] }), { rest: [], working: ["r"], waiting: [] });
  assert.deepEqual(split({ r: { state: "asleep", waits_on_helpers: ["h"] } }, { rest: [], working: [], waiting: ["r"] }), { rest: [], working: [], waiting: ["r"] });
  // No rename: each goes where it belongs; with a fold off, its rows stay in the list.
  const picked = { a: { state: "running" }, b: { state: "asleep", holds_work: true }, c: { state: "asleep" } };
  assert.deepEqual(splitSidebarThreads(["a", "b", "c"], picked, on, none, null), { rest: ["c"], working: ["a"], waiting: ["b"] });
  assert.deepEqual(splitSidebarThreads(["a", "b", "c"], picked, { working: false, waiting: true }, none, null), { rest: ["a", "c"], working: [], waiting: ["b"] });
  assert.deepEqual(splitSidebarThreads(["a", "b", "c"], picked, { working: true, waiting: false }, none, null), { rest: ["b", "c"], working: ["a"], waiting: [] });
  // What needs the member stays in the list whatever it does.
  assert.deepEqual(splitSidebarThreads(["a", "b"], picked, on, new Set(["a", "b"]), null), { rest: ["a", "b"], working: [], waiting: [] });
});

test("a thread's mark says what the hub's status says: a failed turn is failed, not stuck", () => {
  const none = new Set();
  assert.equal(threadMark({ id: "a", state: "warm", last_turn: { how: "failed" } }, none), "failed");
  assert.equal(threadMark({ id: "a", state: "warm", quiet: { stuck_at: 5 }, last_turn: { how: "failed" } }, none), "stuck");
  assert.equal(threadMark({ id: "a", state: "running", last_turn: { how: "failed" } }, none), "running");
  assert.equal(threadMark({ id: "a", state: "warm", turn: "trn_1", last_turn: { how: "failed" } }, none), "running");
  assert.equal(threadMark({ id: "a", state: "warm", last_turn: { how: "failed" } }, new Set(["a"])), "needs");
  assert.equal(threadMark({ id: "a", state: "warm", last_turn: { how: "completed" } }, none), null);
});

test("a running thread whose cloud sandbox is being updated is marked so, and still works", () => {
  const none = new Set();
  const t = { id: "a", state: "running", turn: "trn_1", sandbox_status: "updating" };
  assert.equal(threadMark(t, none), "updating");
  for (const sandbox_status of ["starting", "waking", undefined]) assert.equal(threadMark({ ...t, sandbox_status }, none), "running", String(sandbox_status));
  assert.equal(threadMark(t, new Set(["a"])), "needs", "what needs the member first");
  assert.equal(threadMark({ ...t, quiet: { stuck_at: 5 } }, none), "stuck");
  assert.equal(threadMark({ ...t, state: "queued" }, none), "queued");
  assert.equal(threadMark({ id: "a", state: "warm", sandbox_status: "updating" }, none), null, "no turn waits for it");
  assert.deepEqual(splitWorking(["a"], { a: t }), { rest: [], working: ["a"] }, "in Working all the same");
});

test("Edit is offered on the member's own messages only", () => {
  assert.equal(ownMessage({ kind: "member", member: "mem_me" }, "mem_me"), true);
  assert.equal(ownMessage({ kind: "member", member: "mem_other" }, "mem_me"), false, "another member's");
  assert.equal(ownMessage({ kind: "contact", contact: "ct_1" }, "mem_me"), false, "a contact's");
  assert.equal(ownMessage({ kind: "thread", thread: "thr_1" }, "mem_me"), false, "another thread's");
  assert.equal(ownMessage({ kind: "member", member: "mem_me" }, null), false, "before the hub says who is signed in");
  assert.equal(ownMessage(null, "mem_me"), false);
});

test("a refused edit or a what-stops read is said plainly: never the hub's sentence, an id or a command", () => {
  assert.equal(editRefusal("a member edits only a message he sent"), "You can only edit your own messages.");
  assert.equal(editRefusal("piece 12 of this thread is no message a member sent"), "This message can't be edited.");
  assert.equal(editRefusal("this thread has no version 3"), "This message changed. Try again.");
  assert.equal(editRefusal("thread thr_01J9 does not exist"), "This thread is gone.");
  assert.equal(editRefusal("no answer from the hub"), "Couldn't reach your hub. Try again.");
  assert.equal(editRefusal("`thread.edit` failed: {\"x\":1}"), "That didn't go through. Try again.");
  assert.equal(editRefusal(""), "That didn't go through. Try again.");
  assert.equal(stopsRefusal(new Error("that is not there")), "This is no longer there.");
  assert.equal(stopsRefusal(new Error("`lifecycle.preflight` is not one of the reads")), "Couldn't check what stops.");
  for (const s of [editRefusal("x · y"), stopsRefusal("prj_123 · thr_1")]) assert.ok(!/[·{}`]|_[0-9A-Z]/.test(s), s);
});

// ------------------------------------------------------------- in a real page


const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const J = JSON.stringify;

/** The page's helpers: a windowed list's rows, its scroller, a scroll to a place in it, and what is under the view's centre. */
const HELPERS = `window.__w = {
  rows: (list) => [...list.querySelectorAll(':scope > li:not([data-spacer])')],
  scroller: (el) => { for (let at = el.parentElement; at; at = at.parentElement) if (/(auto|scroll|overlay)/.test(getComputedStyle(at).overflowY)) return at; return document.scrollingElement; },
  // Scrolls the list's scroller so that \`frac\` of the list (0 top, 1 bottom) is at the view's centre (clamped).
  to: (list, frac) => {
    const s = __w.scroller(list);
    const top = list.getBoundingClientRect().top - s.getBoundingClientRect().top + s.scrollTop;
    s.scrollTop = Math.max(0, top + list.offsetHeight * frac - s.clientHeight / 2);
    s.dispatchEvent(new Event('scroll'));
    return s.scrollTop;
  },
  // The scroll at which the list's first rows are in view: 0 where the first one (44 at its tallest on one line) is
  // already, however low, so a blank left there at rest is seen, not scrolled away; more where what stands above the
  // list (a phone's Outcomes) fills the view.
  start: (list) => {
    const s = __w.scroller(list);
    const top = list.getBoundingClientRect().top - s.getBoundingClientRect().top + s.scrollTop;
    return top + 44 <= s.clientHeight ? 0 : Math.round(top - s.clientHeight / 2);
  },
  // Every point down the part of the list in view that is the list's holds a drawn row, never a blank spacer
  // (what lies over it, a bar or a header, is not the list's and is passed by).
  filled: (list) => {
    const s = __w.scroller(list).getBoundingClientRect(), l = list.getBoundingClientRect();
    const top = Math.max(s.top, l.top, 0) + 4, bottom = Math.min(s.bottom, l.bottom, innerHeight) - 4;
    let rows = 0;
    for (let y = top; y < bottom; y += 12) {
      const hit = document.elementFromPoint(l.left + Math.min(l.width / 2, 40), y);
      if (!hit || hit === list || !list.contains(hit)) continue;
      const li = hit.closest('li');
      if (!li || li.parentElement !== list || li.hasAttribute('data-spacer')) return false;
      rows++;
    }
    return rows > 0;
  },
  frames: (n = 3) => new Promise((r) => { const f = () => (n-- <= 0 ? setTimeout(r, 20) : requestAnimationFrame(f)); f(); }),
  // Scrolls to \`frac\` of the list and, a few frames on, says what is drawn there. Never waited for: the demo's agents
  // work on, and a list that grows or shrinks is drawn anew, so a window deaf to scrolls is put right within seconds.
  drawnAt: async (list, frac) => {
    __w.to(list, frac);
    await __w.frames(6);
    const rows = __w.rows(list), last = rows[rows.length - 1];
    return { filled: __w.filled(list), top: __w.scroller(list).scrollTop, first: __w.pos(rows[0]), last: __w.pos(last), size: Number(last.getAttribute('aria-setsize')) };
  },
  pos: (li) => Number(li.getAttribute('aria-posinset')),
  aria: (list) => __w.rows(list).every((li, i, all) => li.getAttribute('aria-setsize') && __w.pos(li) >= 1 && (i === 0 || __w.pos(li) > __w.pos(all[i - 1]))),
};`;

/** Scrolled to its middle, then its end, a windowed list draws the rows there by itself, within a few frames: never blank. */
async function drawsWhereScrolled(app, list) {
  const mid = await app.run(`__w.drawnAt(${list}, 0.5)`);
  assert.ok(mid.filled && mid.first > 1, `scrolled to the middle, its rows are drawn and the first ones gone: ${J(mid)}`);
  const end = await app.run(`__w.drawnAt(${list}, 1)`);
  assert.ok(end.filled && end.last === end.size, `scrolled to the end, the last rows are drawn: ${J(end)}`);
}

const DISCUSSIONS = "document.querySelector('.col section[aria-label=Discussions] > ul')";
/**
 * Presses the Discussions' "Show N more" and gives "All <total>" (what it folds away and the rows drawn above it),
 * read and pressed in one go: the count can move between two reads.
 */
const OPEN_ALL = `(() => { const s = document.querySelector('.col section[aria-label=Discussions]'); const b = s?.querySelector('.row.sb-more[data-more-toggle=expand]'); if (!b) return null; const m = /^Show (\\d+) more$/.exec(b.querySelector('.one').textContent.trim()); if (!m) return null; const t = 'All ' + (Number(m[1]) + s.querySelectorAll('li.trw').length); b.click(); return t; })()`;

/** The sidebar's discussions opened whole ("All N"): windowed past sixty, scrolled through, focus kept on a row scrolled away. */
async function sidebarWindowed(t, width, height) {
  const app = await openApp({ threads: 130, width, height, signal: t.signal });
  try {
    await app.run(HELPERS);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    // Six (and the thread on screen): drawn whole.
    await app.until(`__w.rows(${DISCUSSIONS}).length >= 6`, 20_000);
    assert.equal(await app.run(`${DISCUSSIONS}.querySelectorAll('[data-spacer]').length`), 0, "a short list has no spacers");
    // On a working set, the pages past the first read in first (Load more), then the list folded back to its first rows.
    if (await app.run(`!!window.__pill?.the?.().workingSetActive`)) {
      await app.until(OPEN_ALL, 20_000);
      await loadMorePages(app, "Discussions");
      await app.run(`(() => { document.querySelector('.col section[aria-label=Discussions] .row.sb-more[data-more-toggle=collapse]')?.click(); return true; })()`);
      await app.until(`__w.rows(${DISCUSSIONS}).length >= 6 && ${DISCUSSIONS}.querySelectorAll('[data-spacer]').length === 0`, 10_000);
    }
    const all = await app.until(OPEN_ALL, 20_000);
    const total = Number(all.slice(4));
    assert.ok(total > 60, `${total} discussions`);

    // Past sixty: a window of rows, the rest spacers, and every row says where it sits in the whole list.
    await app.until(`${DISCUSSIONS}.querySelectorAll(':scope > [data-spacer]:not([data-gap="0"])').length > 0`, 10_000);
    const drawn = await app.run(`__w.rows(${DISCUSSIONS}).length`);
    assert.ok(drawn > 0 && drawn < total, `${drawn} of ${total} drawn`);
    assert.ok(await app.run(`__w.aria(${DISCUSSIONS})`), "aria-posinset rises through the rows");
    assert.deepEqual(await app.run(`[...new Set(__w.rows(${DISCUSSIONS}).map((li) => li.getAttribute('aria-setsize')))]`), [String(total)]);
    assert.equal(await app.run(`__w.pos(__w.rows(${DISCUSSIONS})[0])`), 1);
    // Brought into view first: on a phone the outcomes above it can fill the screen.
    await app.run(`__w.to(${DISCUSSIONS}, 0)`);
    assert.ok(await app.until(`__w.filled(${DISCUSSIONS})`), "the rows in view are drawn");

    // Scrolled through: the middle and the end are drawn, never blank; the first rows leave the page.
    await drawsWhereScrolled(app, DISCUSSIONS);
    assert.ok(await app.run(`__w.rows(${DISCUSSIONS}).length < ${total}`));

    // A row holding focus stays drawn, and focused, when it is scrolled far out of the window.
    await app.run(`__w.to(${DISCUSSIONS}, 0)`);
    await app.until(`__w.rows(${DISCUSSIONS}).some((li) => __w.pos(li) === 5)`, 10_000);
    await app.run(`(() => { const li = __w.rows(${DISCUSSIONS}).find((li) => __w.pos(li) === 5); window.__f = li.querySelector('button'); window.__f.focus(); return document.activeElement === window.__f; })()`);
    await app.run(`__w.to(${DISCUSSIONS}, 1)`);
    await app.until(`__w.rows(${DISCUSSIONS}).some((li) => __w.pos(li) === ${total})`, 10_000);
    await new Promise((r) => setTimeout(r, 200));
    assert.ok(await app.run(`window.__f.isConnected && document.activeElement === window.__f`), "the focused row stays in the page, focused");
    // Drawn alone at its place, far above the window (the list's order can move as the demo's agents work).
    assert.ok(await app.run(`(() => { const li = window.__f.closest('li'), r = __w.rows(${DISCUSSIONS}); return r[0] === li && __w.pos(r[1]) > __w.pos(li) + 1 && li.nextElementSibling.matches('[data-spacer]:not([data-gap="0"])'); })()`), "drawn alone, away from the window");
    assert.ok(await app.run(`__w.filled(${DISCUSSIONS})`), "the window itself still drawn");
    // Focus gone, it is let go.
    await app.run(`window.__f.blur()`);
    await app.until(`!window.__f.isConnected`, 5_000);
    return { app, project, total };
  } catch (e) {
    await app.close();
    throw e;
  }
}

test("the sidebar's discussions past sixty, at desktop width: windowed, scrolled, focus and the thread on screen kept drawn", async (t) => {
  const { app, project, total } = await sidebarWindowed(t, 1440, 900);
  try {
    // The thread on screen (near the top) stays drawn at its place with the list scrolled to its end.
    await app.run(`__w.to(${DISCUSSIONS}, 0)`);
    await app.until(`__w.rows(${DISCUSSIONS}).some((li) => __w.pos(li) === 3)`, 10_000);
    const id = await app.run(`__w.rows(${DISCUSSIONS}).find((li) => __w.pos(li) === 3).dataset.threadId`);
    assert.ok(id);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
    // The thread opened first (its opening can set the sidebar back to its top), then scrolled to the end.
    await app.until(`location.hash.endsWith(${J(id)}) && !!document.querySelector('#th-title')`, 10_000);
    await app.until(`(__w.to(${DISCUSSIONS}, 1), __w.rows(${DISCUSSIONS}).some((li) => __w.pos(li) === ${total}))`, 10_000).catch(async (e) => {
      throw new Error(`${e.message}\n${J(await app.run(`({ pos: __w.rows(${DISCUSSIONS}).map((li) => __w.pos(li)), size: [...new Set(__w.rows(${DISCUSSIONS}).map((li) => li.getAttribute('aria-setsize')))], top: __w.scroller(${DISCUSSIONS}).scrollTop, height: __w.scroller(${DISCUSSIONS}).scrollHeight, view: __w.scroller(${DISCUSSIONS}).clientHeight, hash: location.hash })`))}`);
    });
    await new Promise((r) => setTimeout(r, 200));
    const kept = await app.run(`(() => { const li = ${DISCUSSIONS}.querySelector('li[data-thread-id=${J(id)}]'); return li && { pos: __w.pos(li), before: li.previousElementSibling?.matches('[data-spacer]:not([data-gap="0"])') ?? false, after: li.nextElementSibling?.matches('[data-spacer]:not([data-gap="0"])') ?? false, current: !!li.querySelector('[aria-current]'), next: __w.pos(__w.rows(${DISCUSSIONS}).find((x) => x !== li)) }; })()`);
    // Its place can move as the demo's agents work; it stays far above the window, between spacers.
    assert.ok(kept && kept.pos < kept.next - 1, `kept above the window: ${J(kept)}`);
    assert.deepEqual({ ...kept, pos: 0, next: 0 }, { pos: 0, next: 0, before: true, after: true, current: true }, "the thread on screen, drawn at its place between spacers");
    assert.ok(await app.run(`__w.filled(${DISCUSSIONS})`));
  } finally {
    await app.close();
  }
});

test("the sidebar's discussions past sixty, at phone width (390): windowed, scrolled, focus kept drawn", async (t) => {
  const { app } = await sidebarWindowed(t, 390, 844);
  await app.close();
});

test("Home's threads growing past sixty as they arrive: windowed, and drawn through to the end", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(HELPERS);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const HOME = "document.querySelector('.home-th .htl')";
    // A few at first, drawn whole; then more arrive from the hub, past a window.
    for (let n = 0; n < 5; n++) cmd(app.hub, "thread.create", { title: `Errand ${n + 1}` });
    await app.until(`!!${HOME} && __w.rows(${HOME}).length >= 5`, 20_000);
    const first = await app.run(`__w.rows(${HOME}).length`);
    assert.ok(first < 60, `${first} at first`);
    assert.equal(await app.run(`${HOME}.querySelectorAll('[data-spacer]').length`), 0);
    for (let n = 5; n < 90; n++) cmd(app.hub, "thread.create", { title: `Errand ${n + 1}` });
    const total = await app.until(`(() => { const r = __w.rows(${HOME}); const n = Number(r[0]?.getAttribute('aria-setsize')); return n >= ${first + 85} && n; })()`, 30_000);
    await app.until(`${HOME}.querySelectorAll(':scope > [data-spacer]:not([data-gap="0"])').length > 0 && __w.filled(${HOME})`, 10_000);
    assert.ok(await app.run(`__w.rows(${HOME}).length < ${total}`), "windowed once past sixty");
    assert.ok(await app.run(`__w.aria(${HOME})`));
    await drawsWhereScrolled(app, HOME);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------- rows of two heights (Bug 1)

/** Names that wrap to a second line in the sidebar (at both widths), mixed with one-line names in no regular pattern. */
const LONG_NAME = (n) => `Measured thread ${n}: reconcile the payout batches against the bank file before the cut-off`;
const wraps = (n) => n % 5 === 0 || n % 7 === 2 || n % 3 === 1;

/** In the page: the sidebar list's scroller, its rows by thread, and every frame's scrollTop (`__ws.log`). */
const STEPS = `window.__ws = {
  s: () => __w.scroller(${"document.querySelector('.col section[aria-label=Discussions] > ul')"}),
  list: () => document.querySelector('.col section[aria-label=Discussions] > ul'),
  max: () => { const s = __ws.s(); return s.scrollHeight - s.clientHeight; },
  start: () => __w.start(__ws.list()),
  log: [],
  on: false,
  // The first drawn row whose bottom is below the view's top: the row being read, and where it is on screen.
  read: () => {
    const s = __ws.s().getBoundingClientRect();
    const li = __w.rows(__ws.list()).filter((x) => !x.hasAttribute('data-pending')).find((x) => { const r = x.getBoundingClientRect(); return r.height > 0 && r.bottom > s.top + 1 && r.top < s.bottom; });
    return li && { id: li.dataset.threadId, pos: __w.pos(li), y: li.getBoundingClientRect().top };
  },
  at: (id) => { const li = __ws.list().querySelector('li[data-thread-id="' + id + '"]'); return li ? li.getBoundingClientRect().top : null; },
  frames: __w.frames,
};
(function tick() { if (__ws.on) __ws.log.push(Math.round(__ws.s().scrollTop * 10) / 10); requestAnimationFrame(tick); })();
true`;

/** The sidebar's discussions, past sixty, a third or so named long enough to wrap: opened whole ("All N"). */
async function mixedSidebar(t, width, height) {
  const app = await openApp({ threads: 130, width, height, signal: t.signal });
  try {
    const threads = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "thread" }), "--data", app.hub]).toString()).result.map((r) => r.row);
    let long = 0;
    for (const t of threads) {
      const n = Number(/^Measured thread (\d+)$/.exec(t.title ?? "")?.[1] ?? 0);
      if (n && wraps(n)) cmd(app.hub, "thread.rename", { thread: t.id, title: LONG_NAME(n) }), long++;
    }
    assert.ok(long > 40, `${long} long names`);
    await app.run(HELPERS);
    await app.run(STEPS);
    const project = app.world.projects[0];
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const all = await app.until(OPEN_ALL, 20_000);
    await app.until(`${DISCUSSIONS}.querySelectorAll(':scope > [data-spacer]:not([data-gap="0"])').length > 0`, 10_000);
    // Brought into view first: on a phone the outcomes above it can fill the screen.
    await app.run(`(__ws.s().scrollTop = __ws.start(), __ws.frames(6))`);
    await app.until(`__w.filled(${DISCUSSIONS})`, 10_000);
    // The long names wrapped (and the list is mixed): two heights of row, at least 16 apart. On a phone every row keeps
    // the 44 touch height, a long name clamped inside it: one height there, the list scrolled all the same.
    if (width > 600) await app.until(`(() => { const h = __w.rows(${DISCUSSIONS}).filter((li) => !li.hasAttribute('data-pending')).map((li) => li.getBoundingClientRect().height); return h.length > 10 && Math.max(...h) - Math.min(...h) >= 16; })()`, 10_000);
    return { app, total: Number(all.slice(4)) };
  } catch (e) {
    await app.close();
    throw e;
  }
}

for (const [width, height] of [
  [1440, 900],
  [390, 844],
]) {
  test(`sidebar rows of two heights past sixty scroll smoothly (${width}x${height}): one way only, the row read never jumps, still at rest`, async (t) => {
    const { app, total } = await mixedSidebar(t, width, height);
    try {
      const max = await app.run(`__ws.max()`);
      assert.ok(max > 1500, `the list scrolls: ${max}`);

      // Steps of exactly 90px: the row read moves by exactly the step each time, never by a row's height more or less.
      const step = async (by) => {
        const was = await app.run(`__ws.read()`);
        const top = await app.run(`__ws.s().scrollTop`);
        assert.ok(was, `a row drawn in view at ${top}`);
        await app.run(`(__ws.s().scrollTop = ${top + by}, __ws.frames(4))`);
        const now = await app.run(`({ y: __ws.at(${J(was.id)}), top: __ws.s().scrollTop, start: __ws.start(), max: __ws.max() })`);
        // Clamped at the end, or past the list's first rows: the step was not whole, or no row is left to read.
        if (top + by <= now.start || top + by >= now.max - 1) return null;
        return { pos: was.pos, moved: now.y === null ? null : Math.round((now.y - was.y) * 10) / 10 };
      };
      const jumps = [];
      // First, on the list as it opened: the end reached at once, then up in steps through rows never drawn (guessed
      // until they are, and measured as they come into the margin above the view).
      await app.run(`(__ws.s().scrollTop = __ws.max(), __ws.frames(6))`);
      await app.until(`__w.rows(${DISCUSSIONS}).some((li) => __w.pos(li) === ${total})`, 10_000);
      let ups = 0;
      for (let i = 0; i < 400; i++) {
        const r = await step(-90);
        if (r === null) break;
        ups++;
        if (r.moved === null || Math.abs(r.moved - 90) > 1.5) jumps.push({ up: true, ...r });
      }
      assert.ok(ups > 10, `${ups} steps up`);
      assert.deepEqual(jumps, [], `up from the end, the row read moved by the step alone: ${J(jumps.slice(0, 12))}`);
      // Back at the top, the first row is there.
      await app.run(`(__ws.s().scrollTop = __ws.start(), __ws.frames(6))`);
      assert.equal(await app.run(`__w.pos(__w.rows(${DISCUSSIONS})[0])`), 1);

      // Partway down, a row in the margin above the view (drawn, out of sight) renamed to a name on two lines, and the
      // list made narrower and wider again (names rewrap, every height measured again): the row read stays put.
      const stays = async (what, change, done) => {
        const was = await app.run(`__ws.read()`);
        assert.ok(was, `${what}: a row drawn in view`);
        await change();
        if (done) await app.until(done, 10_000);
        await app.run(`__ws.frames(8)`);
        const y = await app.run(`__ws.at(${J(was.id)})`);
        assert.ok(y !== null && Math.abs(y - was.y) <= 1, `${what}: the row read stays put (${was.y} -> ${y})`);
      };
      await app.run(`(__ws.s().scrollTop = Math.round(__ws.max() * 0.5), __ws.frames(8))`);
      const above = await app.run(`(() => { const top = __ws.s().getBoundingClientRect().top; const li = __w.rows(__ws.list()).filter((x) => !x.hasAttribute('data-pending') && x.getBoundingClientRect().bottom < top - 4).find((x) => /^Measured thread \\d+$/.test(x.querySelector('.one')?.textContent.trim() ?? '')); return li && { id: li.dataset.threadId, h: li.getBoundingClientRect().height }; })()`);
      assert.ok(above, "a one-line row drawn above the view");
      await stays(
        "a row above renamed onto two lines",
        async () => cmd(app.hub, "thread.rename", { thread: above.id, title: LONG_NAME(9999) }),
        width > 600 ? `(() => { const li = __ws.list().querySelector('li[data-thread-id="${above.id}"]'); return li && li.getBoundingClientRect().height > ${above.h + 10}; })()` : `!!__ws.list().querySelector('li[data-thread-id="${above.id}"]')?.textContent.includes('9999')`,
      );
      await stays("the list made narrower", () => app.run(`(__ws.list().style.width = (__ws.list().clientWidth - 90) + 'px', true)`));
      await stays("the list made wider again", () => app.run(`(__ws.list().style.width = '', true)`));

      // The same wherever the list is read and however much its width changes, both ways: the rows above are all taller or
      // shorter at once, and the window must still be drawn around the row read. Near the end
      // (0.9) a list that gets shorter also has its scroll cut short by the browser, which must not be made up for twice.
      const lost = [];
      for (const frac of [0.15, 0.3, 0.45, 0.6, 0.75, 0.9]) {
        for (const by of [40, 90, 130]) {
          await app.run(`(__ws.s().scrollTop = Math.round(__ws.max() * ${frac}), __ws.frames(8))`);
          for (const to of [`(__ws.list().clientWidth - ${by}) + 'px'`, "''"]) {
            const was = await app.run(`__ws.read()`);
            assert.ok(was, `a row drawn in view at ${frac}`);
            await app.run(`(__ws.list().style.width = ${to}, __ws.frames(8))`);
            const y = await app.run(`__ws.at(${J(was.id)})`);
            if (y === null || Math.abs(y - was.y) > 1) lost.push({ frac, by, narrower: to !== "''", pos: was.pos, was: was.y, y });
          }
        }
      }
      assert.deepEqual(lost, [], `at another width the row read stays put: ${J(lost)}`);

      // Real wheels down to the end and back up: every frame's scrollTop goes one way only (no stutter back and forth).
      await app.run(`(__ws.s().scrollTop = __ws.start(), __ws.frames(6))`);
      const at = await app.run(`(() => { const r = __ws.list().getBoundingClientRect(), s = __ws.s().getBoundingClientRect(); return { x: r.left + Math.min(r.width / 2, 60), y: (Math.max(r.top, s.top) + Math.min(r.bottom, s.bottom)) / 2 }; })()`);
      for (const [dir, done] of [
        [1, `__ws.s().scrollTop >= __ws.max() - 1`],
        [-1, `__ws.s().scrollTop <= 0`],
      ]) {
        await app.run(`(__ws.log = [], __ws.on = true, true)`);
        // The demo's agents work on: a thread joining the list as its end is reached puts the end a row further down. So
        // the end is where the wheel still is a few frames on, looked at in one go with what is asserted of it.
        let end;
        let turns = 0;
        do {
          for (; turns < 120 && !(await app.run(done)); turns++) {
            await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY: dir * 120 });
            await app.run(`__ws.frames(2)`);
          }
          await app.run(`__ws.frames(10)`);
          end = await app.run(`({ done: ${done}, top: __ws.s().scrollTop, max: __ws.max(), log: __ws.log })`);
        } while (!end.done && turns < 120);
        await app.run(`(__ws.on = false, true)`);
        const log = end.log;
        assert.ok(end.done, `wheeled ${dir > 0 ? "down to the end" : "back to the top"}: ${end.top} of ${end.max} after ${turns} turns`);
        const back = log.map((v, i) => (i ? (v - log[i - 1]) * dir : 0)).filter((d) => d < -1);
        assert.deepEqual(back, [], `wheeled ${dir > 0 ? "down" : "up"}: the scroll never went back (${back.length} reversals in ${log.length} frames)`);
        // Wheeled back to the column's top, a phone's list can be under the view again: brought back into it.
        if (dir < 0) await app.run(`(__ws.s().scrollTop = __ws.start(), __ws.frames(6))`);
        assert.ok(await app.run(`__w.filled(${DISCUSSIONS}) && __w.aria(${DISCUSSIONS})`));
      }

      // Down from the top in steps.
      await app.run(`(__ws.s().scrollTop = __ws.start(), __ws.frames(4))`);
      let downs = 0;
      for (let i = 0; i < 400; i++) {
        const r = await step(90);
        if (r === null) break;
        downs++;
        if (r.moved === null || Math.abs(r.moved + 90) > 1.5) jumps.push({ down: true, ...r });
      }
      assert.ok(downs > 10, `${downs} steps down`);
      assert.deepEqual(jumps, [], `down from the top, the row read moved by the step alone: ${J(jumps.slice(0, 12))}`);

      // Left alone partway down (where long and short rows meet), nothing moves: no frame-after-frame correction.
      await app.run(`(__ws.s().scrollTop = Math.round(__ws.max() * 0.45), __ws.frames(6))`);
      await app.run(`(__ws.log = [], __ws.on = true, true)`);
      await sleep(700);
      const rest = await app.run(`(__ws.on = false, __ws.log)`);
      assert.ok(rest.length > 5 && rest.every((v) => v === rest[0]), `at rest: ${J([...new Set(rest)])}`);
      assert.ok(await app.run(`__w.filled(${DISCUSSIONS})`));
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------- the focused row held in place (#99441)

/** In the page: where a row stands on screen, on every frame (`__wf.log`), and whether it and its ring are inside the column. */
const FOCUS = `window.__wf = {
  list: () => ${DISCUSSIONS},
  s: () => __w.scroller(__wf.list()),
  li: (id) => __wf.list().querySelector('li[data-thread-id="' + id + '"]'),
  clip: () => { const r = __wf.s().getBoundingClientRect(); return { top: Math.max(0, r.top), bottom: Math.min(innerHeight, r.bottom) }; },
  // The ring is drawn up to 4 px outside the row's own control.
  at: (id) => { const li = __wf.li(id); if (!li) return null; const r = li.getBoundingClientRect(), c = __wf.clip(); return { y: r.top, h: r.height, pos: __w.pos(li), inside: r.top - 4 >= c.top && r.bottom + 4 <= c.bottom, out: r.bottom <= c.top || r.top >= c.bottom, top: __wf.s().scrollTop, focused: li.contains(document.activeElement) }; },
  // Scrolls the column, then puts the focus on the last row wholly in view (or the first), ring and all.
  focusLast: async (top, first = false) => {
    document.activeElement?.blur?.();
    __wf.s().scrollTop = top;
    await __w.frames(8);
    const ids = __w.rows(__wf.list()).map((li) => li.dataset.threadId).filter((id) => id && __wf.at(id).inside);
    return __wf.focusOn(ids[first ? 0 : ids.length - 1]);
  },
  focusOn: async (id) => {
    if (!id) return null;
    __wf.li(id).querySelector('.row').focus({ preventScroll: true, focusVisible: true });
    await __w.frames(8);
    return { id, ...__wf.at(id) };
  },
  log: [], tops: [], on: null,
  watch: (id) => { __wf.log = []; __wf.tops = []; __wf.on = id; return true; },
  first: () => __w.rows(__wf.list())[0]?.dataset.threadId,
  size: () => Number(__w.rows(__wf.list())[0]?.getAttribute('aria-setsize')),
};
(function tick() { if (__wf.on) { const a = __wf.at(__wf.on); __wf.log.push(a && Math.round(a.y * 10) / 10); __wf.tops.push(__wf.s().scrollTop); } requestAnimationFrame(tick); })();
true`;

for (const { name, width, height, coarse, threads } of [
  { name: "phone", width: 390, height: 844, coarse: true, threads: 45 },
  { name: "tablet", width: 834, height: 1194, coarse: true, threads: 50 },
  { name: "desktop", width: 1440, height: 900, coarse: false, threads: 55 },
  { name: "phone, past sixty", width: 390, height: 844, coarse: true, threads: 80 },
  { name: "desktop, past sixty", width: 1440, height: 900, coarse: false, threads: 90 },
]) {
  test(`the focused row stays where it is as threads come, go and jump to the top above it (${name}, ${width}x${height}, ${threads} threads)`, async (t) => {
    const app = await openApp({ quiet: true, width, height, signal: t.signal });
    try {
      // A project of its own whose discussions never run a turn: only what is done below moves its rows.
      const madeId = (out) => out.result.output.row.id;
      const project = madeId(cmd(app.hub, "project.create", { name: "Held in place" }));
      const setup = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "project" }), "--data", app.hub]).toString()).result.map((r) => r.row).find((p) => p.id === project)?.setup_thread;
      if (setup) cmd(app.hub, "thread.archive", { thread: setup });
      let order = [];
      const create = (title) => {
        const id = madeId(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" }));
        order = [id, ...order];
        return id;
      };
      for (let n = 1; n <= threads; n++) create(`Held ${n}`);
      const top = (id) => {
        order = [id, ...order.filter((k) => k !== id)];
        const out = cmd(app.hub, "thread.reorder", { project, order });
        assert.ok(out.ok !== false, J(out));
      };
      if (coarse) {
        const m = (k, value) => ({ name: k, value });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse"), m("prefers-reduced-motion", "no-preference")] });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
        await app.until(`typeof __pill !== 'undefined' && !!__pill.nav && matchMedia('(pointer: coarse)').matches && !!document.querySelector('.app.r27')`, 30_000);
      }
      await app.run(HELPERS);
      await app.run(FOCUS);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(OPEN_ALL, 20_000);
      await loadMorePages(app, "Discussions");
      await app.until(`__wf.size() === ${threads} && __wf.first() === ${J(order[0])} && __w.filled(__wf.list())`, 20_000);
      assert.equal(await app.run(`__wf.list().querySelectorAll('[data-spacer]').length > 0`), threads >= 60, "windowed past sixty alone");
      const room = await app.run(`__wf.s().scrollHeight - __wf.s().clientHeight`);
      assert.ok(room > 250, `the column scrolls by ${room}`);
      const mid = Math.round(Math.min(room * 0.5, 600));

      /** The focused row through one change: on every frame, until well after any move has played. */
      const held = async (what, was, change, done, by) => {
        await app.run(`__wf.watch(${J(was.id)})`);
        await change();
        await app.until(done, 10_000);
        await sleep(600);
        const now = await app.run(`({ ...__wf.at(${J(was.id)}), log: __wf.log })`);
        await app.run(`((__wf.on = null), true)`);
        const off = now.log.filter((y) => y === null || Math.abs(y - was.y) > 1);
        assert.deepEqual(off, [], `${what}: on no frame is the focused row off ${was.y} (${off.length} of ${now.log.length})`);
        assert.ok(now.log.length > 5, `${now.log.length} frames seen`);
        assert.ok(Math.abs(now.y - was.y) <= 1 && now.inside, `${what}: in place, its ring inside the column: ${J({ ...now, log: 0 })}`);
        assert.ok(now.focused, `${what}: still focused`);
        assert.ok(Math.abs(now.top - was.top - by) <= 1, `${what}: scrolled by ${by}: ${was.top} -> ${now.top}`);
        return { ...was, ...now };
      };
      let was = await app.run(`__wf.focusLast(${mid})`);
      assert.ok(was?.focused && was.inside && was.top > 0, `the last row in view, focused: ${J(was)}`);
      const below = order[order.length - 2];
      assert.ok(order.indexOf(was.id) < order.length - 3, "rows left below it");
      was = await held("a thread below jumps to the top", was, () => top(below), `__wf.at(${J(was.id)}).pos === ${was.pos + 1}`, was.h);
      was = await held("a new thread comes in at the top", was, () => create("Come in"), `__wf.size() === ${threads + 1} && __wf.at(${J(was.id)}).pos === ${was.pos + 1}`, was.h);
      const above = order[1];
      was = await held("a thread above is settled", was, () => (cmd(app.hub, "thread.archive", { thread: above }), (order = order.filter((k) => k !== above))), `__wf.size() === ${threads}`, -was.h);

      /** A change the scroll is left alone through. */
      const left = async (what, change, done) => {
        const from = await app.run(`(__wf.watch(${J(was.id)}), __wf.s().scrollTop)`);
        change();
        await app.until(done, 10_000);
        await sleep(400);
        const tops = await app.run(`((__wf.on = null), __wf.tops)`);
        assert.ok(tops.length > 5, `${tops.length} frames seen`);
        assert.deepEqual(tops.filter((to) => Math.abs(to - from) > 1), [], `${what}: on every frame the scroll is left at ${from}`);
      };
      // The focused row jumping to the top itself is not followed (Chrome would scroll to it).
      await left("the focused row jumps", () => top(was.id), `__wf.at(${J(was.id)}).pos === 1`);
      // Scrolled out of view, it is not pulled back into it, nor is the reader moved on its account.
      was = await app.run(`__wf.focusLast(${Math.round(mid / 4) + 1}, true)`);
      assert.ok(was?.focused, J(was));
      await app.run(`(__wf.s().scrollTop = __wf.s().scrollHeight, __w.frames(8))`);
      assert.ok(await app.run(`__wf.at(${J(was.id)}).out`), "scrolled out of view");
      const next = order[order.length - 1];
      await left("the focused row out of view", () => top(next), `__wf.size() === ${threads} && __wf.at(${J(was.id)}).pos === ${order.indexOf(was.id) + 2}`);
      const gone = await app.run(`__wf.at(${J(was.id)})`);
      assert.ok(gone.out && gone.focused, `still out of view, still focused: ${J(gone)}`);
      // Nor is it gone to as it jumps itself from out of view.
      await left("the focused row jumps from out of view", () => top(was.id), `__wf.at(${J(was.id)}).pos === 1`);
      // Threads pinned over the rest: a bumped one comes to under them, not to the list's top. The first of the rest,
      // focused, is held as the row right under it jumps over it, and not followed as it jumps back itself.
      const pins = order.slice(0, 3);
      await app.run(`(document.activeElement?.blur?.(), __wf.s().scrollTop = 30, __w.frames(8))`);
      for (const id of pins) cmd(app.hub, "thread.pin", { thread: id, on: true });
      await app.until(`__wf.li(${J(pins[2])})?.classList.contains("pin-end")`, 10_000);
      const [lead, under] = order.slice(3);
      was = await app.run(`__wf.focusOn(${J(lead)})`);
      assert.ok(was?.focused && was.inside && was.top > 0 && was.pos === 4, `the first under the pinned, focused: ${J(was)}`);
      const putUnderPins = (id) => {
        order = [...pins, id, ...order.filter((k) => k !== id && !pins.includes(k))];
        const out = cmd(app.hub, "thread.reorder", { project, order });
        assert.ok(out.ok !== false, J(out));
      };
      was = await held("the row right under it jumps to under the pinned", was, () => putUnderPins(under), `__wf.at(${J(lead)}).pos === 5 && __wf.at(${J(under)}).pos === 4`, was.h);
      await left("the focused row jumps to under the pinned", () => putUnderPins(lead), `__wf.at(${J(lead)}).pos === 4`);
      for (const id of pins) cmd(app.hub, "thread.pin", { thread: id, on: false });
      await app.until(`!__wf.list().querySelector("li.pin-end")`, 10_000);
      // Moved up with the keyboard past the edge of the view, it is followed (by Chrome: a focused row put elsewhere in
      // the page). Moved down, it is the row under it that is put over it: held where it is, in a list of any length.
      const step = (key) => app.run(`(document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: ${J(key)}, altKey: true, bubbles: true, cancelable: true })), true)`);
      const stepped = (id, pos, to) => {
        order = order.filter((k) => k !== id);
        order.splice(pos - 1 + to, 0, id);
      };
      was = await app.run(`__wf.focusLast(${mid}, true)`);
      assert.ok(was?.focused && was.pos > 4, J(was));
      for (let n = 1; n <= 3; n++) {
        await step("ArrowUp");
        await app.until(`__wf.at(${J(was.id)}).pos === ${was.pos - n}`, 10_000);
        await sleep(300);
        const at = await app.run(`__wf.at(${J(was.id)})`);
        assert.ok(at.focused && !at.out, `ArrowUp ${n}, in sight: ${J(at)}`);
      }
      stepped(was.id, was.pos, -3);
      was = await app.run(`__wf.focusLast(${mid})`);
      assert.ok(was?.focused, J(was));
      const from = was.pos;
      for (let n = 1; n <= 3; n++) was = await held(`ArrowDown ${n}`, was, () => step("ArrowDown"), `__wf.at(${J(was.id)}).pos === ${from + n}`, was.h);
      stepped(was.id, from, 3);
      // Down past the foot from the very top, where nothing is held, it is followed in a windowed list (by Chrome). In one
      // drawn whole Chrome moves the row under it instead, and so never scrolls.
      if (threads >= 60) {
        was = await app.run(`__wf.focusLast(0)`);
        assert.ok(was?.focused && was.top === 0, J(was));
        for (let n = 1; n <= 4; n++) {
          await step("ArrowDown");
          await app.until(`__wf.at(${J(was.id)})?.pos === ${was.pos + n}`, 10_000);
          await sleep(300);
          const at = await app.run(`__wf.at(${J(was.id)})`);
          assert.ok(at.focused && !at.out, `ArrowDown ${n} from the very top, in sight: ${J(at)}`);
        }
        stepped(was.id, was.pos, 4);
      }
      // At the column's very top, it stays there. First the time the sidebar keeps the focus on a row moved with the
      // keyboard runs out (`keptFocus`): until then it takes it back from another row as the list changes.
      await sleep(3200);
      was = await app.run(`__wf.focusLast(0)`);
      assert.ok(was?.focused && was.top === 0, J(was));
      const last = order[order.length - 1];
      await left("at the very top", () => top(last), `__wf.first() === ${J(last)}`);
      assert.equal(await app.run(`__wf.s().scrollTop`), 0);
    } finally {
      await app.close();
    }
  });
}
