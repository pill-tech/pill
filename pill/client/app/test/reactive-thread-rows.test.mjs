// Rows no view watches (#14841 P2-2 follow-up): `the().row` holds a row only while some view on screen watches it, so
// since Search stopped watching every thread a bare `the().row("thread", id)` (or a role's) came back empty on a fresh
// page, or for a thread no screen had open. Each caller now watches what it draws (`useRowsOf`, `useRow`, asked of the
// hub by id on a working set) or, for a press, reads the copy once and the hub by id (`readLocalRow`,
// `threadOrFetched`). Here: the pane's tray and discussion lines (`thread/threadRows.ts`), an unresolved ask opened in
// its thread's project (`attach/entities.ts`), a file link opened with its thread unwatched (`files/threadFile.ts`),
// the composer's referenced threads kept across a send's optimistic clear, Find's thread opened in its own project, and
// the dead `useReaching().ofThread` gone. The fresh-load tray itself, in a real Chrome: `tray-fresh-load-browser.test.mjs`.
// Its follow-up (Review 1 #33092 M1-M7 and the audit of the peeks left): the composer's kept rows, the computer-use wait
// line's holder and Find's late open as behaviour (`keptRows`, `holderName`, `findThreadOpener`); only helpers and peers
// the pane may draw watched; a file link that needs no thread row never waits on one; a secret ask's chain walked by
// `parent.thread` and watched; the lineage's roles watched.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_FRAMES, load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const id = (prefix, n) => `${prefix}_01M9F7${String(n).padStart(20, "0")}`;
const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));

// ── paging.ts: a row read past what is watched ──────────────────────────────────────────────────────────────────────

const P = await load("paging");

test("a row no view watches is read once from the copy, else a thread asked of the hub by id; a silent copy never holds a press", async () => {
  // Watched elsewhere: `row` answers at once, nothing watched.
  let watched = 0;
  const held = { row: (kind, id) => (kind === "thread" ? { id, project: "prj_a" } : null), watchRow: () => (watched++, () => {}) };
  assert.deepEqual(await P.readLocalRow(held, "thread", "thr_1"), { id: "thr_1", project: "prj_a" });
  assert.equal(watched, 0, "the copy's watched row first");

  // Watched by none: watched once, let go at its first answer (told inside `watchRow`, before its stop is given back).
  const stops = [];
  const onDisk = new Map([["ask:ask_1", { id: "ask_1", thread: "thr_2" }]]);
  const disk = (sync) => ({
    row: () => undefined,
    watchRow: (kind, id, fn) => {
      const answer = () => fn(onDisk.get(`${kind}:${id}`) ?? null, false);
      if (sync) answer();
      else setTimeout(answer, 5);
      const stop = { kind, id, stopped: false };
      stops.push(stop);
      return () => void (stop.stopped = true);
    },
  });
  assert.deepEqual(await P.readLocalRow(disk(false), "ask", "ask_1"), { id: "ask_1", thread: "thr_2" });
  assert.deepEqual(await P.readLocalRow(disk(true), "ask", "ask_1"), { id: "ask_1", thread: "thr_2" }, "a row told at once");
  assert.equal(await P.readLocalRow(disk(false), "ask", "ask_none"), null, "the copy holds none");
  assert.equal(stops.length, 3);
  assert.ok(stops.every((s) => s.stopped), "every watch let go");

  // A copy that never answers: let go after the timeout, null.
  const silent = { row: () => undefined, watchRow: (kind, id) => (stops.push({ kind, id, stopped: false }), () => void (stops.at(-1).stopped = true)) };
  const t0 = Date.now();
  assert.equal(await P.readLocalRow(silent, "thread", "thr_3", 30), null);
  assert.ok(Date.now() - t0 < 1_000);
  assert.equal(stops.at(-1).stopped, true);
  assert.equal(P.LOCAL_ROW_MS, 500);
  // No watch to read through (a stand-in copy), no id, a copy that throws: null at once.
  assert.equal(await P.readLocalRow({ row: () => undefined }, "thread", "thr_4"), null);
  assert.equal(await P.readLocalRow(held, "thread", ""), null);
  assert.equal(await P.readLocalRow({ row: () => { throw new Error("not started"); } }, "thread", "thr_5"), null);

  // A thread: the copy's, else (a working set) the hub's by id, else null; a failed ask is null.
  const calls = [];
  const wire = (ws, answer) => ({ ...disk(false), workingSetActive: ws, fetchThreads: async (ids) => (calls.push(ids), typeof answer === "function" ? answer() : answer) });
  onDisk.set("thread:thr_disk", { id: "thr_disk", project: "prj_disk" });
  assert.deepEqual(await P.threadOrFetched(wire(true, []), "thr_disk"), { id: "thr_disk", project: "prj_disk" });
  assert.equal(calls.length, 0, "the copy's row first");
  assert.deepEqual(await P.threadOrFetched(wire(true, [{ id: "thr_x" }, { id: "thr_far", project: "prj_far" }]), "thr_far"), { id: "thr_far", project: "prj_far" });
  assert.deepEqual(calls, [["thr_far"]]);
  assert.equal(await P.threadOrFetched(wire(true, [{ id: "thr_x" }]), "thr_gone"), null, "the hub left it out");
  assert.equal(await P.threadOrFetched(wire(false, [{ id: "thr_far" }]), "thr_far"), null, "an older hub: nothing asked");
  assert.equal(calls.length, 2);
  assert.equal(await P.threadOrFetched(wire(true, () => Promise.reject(new Error("offline"))), "thr_far"), null, "a failed ask falls back");
  assert.equal(await P.threadOrFetched(wire(true, []), ""), null);
});

// ── thread/threadRows.ts: the pure halves ────────────────────────────────────────────────────────────────────────────

const R = await load("thread/threadRows", {
  ...SYNC_FRAMES,
  "../sync": "const the = () => ({ row: () => undefined }), useRowsOf = () => () => [], hydrator = { want() {} }, link = () => 1, workingSetActive = () => false;",
  "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v)), cap = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);",
  "./PeerCard": "const peerTitle = (row, label, fallback) => (row?.title || label || fallback);",
});

test("a live discussion with Hive is a discussion line only once its role is read; until then it is a started thread", () => {
  const ME = id("thr", 1);
  const HIVE = id("rol", 1);
  const WORKER = id("rol", 2);
  const kids = [
    { id: id("thr", 3), title: "Worker run", role: WORKER, project: "prj_a", created_rev: 30, parent: { thread: ME, as: "made" } },
    { id: id("thr", 2), title: "Ship plan", role: HIVE, project: "prj_a", created_rev: 20, origin: { thread: ME } },
    { id: ME, title: "Itself", created_rev: 1 },
    { id: id("thr", 4), title: "Elsewhere", role: HIVE, created_rev: 40, origin: { thread: id("thr", 9) } },
  ];
  // Cold: no role read yet. Nothing is a discussion (the old peek read the role once and never again).
  const cold = R.startedLines(kids, () => undefined, ME);
  assert.deepEqual(cold.map((l) => [l.thread, l.discussion]), [[id("thr", 2), false], [id("thr", 3), false], [id("thr", 4), false]], "oldest first, never itself");
  // The roles come: the one opened from here for its project's Hive is a discussion; one opened elsewhere is not.
  const roles = new Map([[HIVE, { id: HIVE, project_role: "hive" }], [WORKER, { id: WORKER, name: "workhorse" }]]);
  const warm = R.startedLines(kids, (r) => roles.get(r), ME);
  assert.deepEqual(warm.map((l) => [l.thread, l.discussion]), [[id("thr", 2), true], [id("thr", 3), false], [id("thr", 4), false]]);
  assert.deepEqual(warm[0], { thread: id("thr", 2), title: "Ship plan", project: "prj_a", discussion: true });
  // The memo's equality reads each line's four fields: the role coming changes it.
  assert.equal(R.sameStarted(cold, warm), false);
  assert.equal(R.sameStarted(warm, R.startedLines(kids.map((k) => ({ ...k, last_line: "new" })), (r) => roles.get(r), ME)), true, "a field the lines do not read changes nothing");
});

test("the threads the turns and the row name, besides the started ones, are watched: live helpers, peers asked, and the thread waited on", () => {
  const ME = id("thr", 1);
  const ask = (peerThread, state = "waiting", direction = "outgoing") => ({ kind: "peer_ask", peerThread, state, direction, blocking: true });
  const turns = [
    { kind: "me", key: "m1" },
    { kind: "ag", key: "a1", blocks: [{ kind: "helper", thread: id("thr", 7), state: "running" }, { kind: "text" }, ask(id("thr", 5)), ask("")] },
    { kind: "ag", key: "a2", blocks: [{ kind: "helper", thread: id("thr", 2), state: "running" }, { kind: "helper", thread: ME, state: "running" }, { kind: "helper", thread: id("thr", 7), state: "running" }] },
  ];
  const known = new Map([[id("thr", 2), {}]]);
  assert.deepEqual(R.extraThreadIdsOf(turns, id("thr", 6), ME, known), [id("thr", 5), id("thr", 6), id("thr", 7)], "sorted, once each, never itself nor a started one");
  assert.deepEqual(R.extraThreadIdsOf([], "", ME, known), []);
  // M6: what the pane never draws is never watched nor asked of the hub: a settled helper (the group draws live ones
  // alone), a question asked of this thread, one answered or ended. A queued or stuck helper and a sent question are.
  const quiet = [
    {
      kind: "ag",
      key: "a3",
      blocks: [
        { kind: "helper", thread: id("thr", 10), state: "done" },
        { kind: "helper", thread: id("thr", 11), state: "failed" },
        { kind: "helper", thread: id("thr", 12), state: "queued" },
        { kind: "helper", thread: id("thr", 13), state: "stuck" },
        ask(id("thr", 14), "waiting", "incoming"),
        ask(id("thr", 15), "answered"),
        ask(id("thr", 16), "ended"),
        ask(id("thr", 17), "sent"),
      ],
    },
  ];
  assert.deepEqual(R.extraThreadIdsOf(quiet, "", ME, known), [id("thr", 12), id("thr", 13), id("thr", 17)]);
  // The thread waited on is watched whatever the turns say of it.
  assert.deepEqual(R.extraThreadIdsOf(quiet, id("thr", 10), ME, known), [id("thr", 10), id("thr", 12), id("thr", 13), id("thr", 17)]);
  assert.equal(R.sameIds([id("thr", 5)], [id("thr", 5)]), true);
  assert.equal(R.sameIds([id("thr", 5)], [id("thr", 6)]), false);
});

test("a background thread's state reads its row, the fallback while none is held", () => {
  assert.equal(R.threadStateOf(undefined, "running"), "running");
  assert.equal(R.threadStateOf(null, "done"), "done");
  assert.equal(R.threadStateOf({ state: "queued" }, "x"), "queued");
  assert.equal(R.threadStateOf({ state: "running", quiet: { stuck_at: 5 } }, "x"), "stuck");
});

test("Thread.tsx wires the rows it draws through threadRows, and keeps the row it already watches", () => {
  const thread = source("thread/Thread.tsx");
  const rows = source("thread/threadRows.ts");
  // `started` (the discussion lines) reads the roles watched before it; the tray after the turns.
  assert.ok(thread.indexOf("const children = useChildRoles(") < thread.indexOf("const started = createMemo("));
  assert.ok(thread.indexOf("const started = createMemo(") < thread.indexOf("const turns = createMemo<Turn[]>("));
  assert.ok(thread.indexOf("const turns = createMemo<Turn[]>(") < thread.indexOf("useTrayRows({"));
  assert.ok(thread.indexOf("const waitingByAction = createMemo(") < thread.indexOf("useTrayRows({"), "every accessor handed over is made before it");
  // No bare peek at a thread or role the tray draws is left in the pane.
  assert.doesNotMatch(thread, /peerTitle\(the\(\)\.row\("thread"/);
  assert.doesNotMatch(thread, /made: str\(\(the\(\)\.row\("thread", id\)/);
  assert.doesNotMatch(thread, /const r = the\(\)\.row\("role", str\(t\.role\)\);/);
  // The one kept: `row()` is `useRow("thread", tid)` already.
  assert.match(thread, /const r = row\(\) \?\? the\(\)\.row\("thread", props\.id\);/);
  // The pane's hydration of the extra threads, keyed on a memo (an effect runs again on every run of its compute).
  assert.match(rows, /const extraThreadsWanted = createMemo\(\(\) => \(workingSetActive\(\) && extraThreadIds\(\)\.length \? `\$\{link\(\)\}\\u0000\$\{extraThreadIds\(\)\.join\(","\)\}` : ""\)\);/);
  assert.match(rows, /createEffect\(extraThreadsWanted, \(w\) => \{/);
  // M5: the discussion lines read the watched role through `roleOf` (its peek never throws before the app has a line).
  assert.match(thread, /const started = createMemo\(\(\) => startedLines\(children\.childById\(\)\.values\(\), children\.roleOf, props\.id\), \{ equals: sameStarted \}\);/);
  // M1: Find's open and the wait line are the helpers tested below, wired as the pane reads them. Find's press opens as
  // a jump across the app (#31374): Back returns to where it was found (#38479: the sidebar's on a desktop).
  assert.match(thread, /const openFound = findThreadOpener\(\{\s*gen: findOpens,\s*known: \(t\) => watchedThreads\(\)\.get\(t\) \?\? peek\("thread", t\),\s*fetch: \(t\) => threadOrFetched\(the\(\), t\),\s*here: \(\) => str\(row\(\)\?\.project\) \|\| null,\s*open: openJump,/);
  assert.match(thread, /openThread: \(t\) => void openFound\(t\),/);
  assert.match(thread, /waitLine\(holderName\(holder\(\), holderRole\(\), \(id\) => peek\("role", id\)\), /);
  // M5: what the halves give back is what the pane reads.
  assert.match(rows, /return \{ childById, childRoleIds, childRoles, roleOf \};/);
  assert.match(rows, /return \{ watchedThreads, peerHolding, trayItems \};/);
});

test("M1/M7: the composer keeps the rows its draft referenced past a send's clear, for that draft alone, at most a cap", () => {
  const A = id("thr", 1);
  const B = id("thr", 2);
  const kept = R.keptRows();
  // The draft references A and B: the watch brings their rows.
  kept.take("draft:x", new Map([[A, { id: A, title: "A" }], [B, { id: B, title: "B" }]]));
  // Sent: `clearAttached` empties the references at once, so the watch now holds none of them...
  kept.take("draft:x", new Map());
  // ...and a refusal naming A, come back after, still reads its row.
  assert.deepEqual(kept.get(A), { id: A, title: "A" });
  assert.deepEqual(kept.get(B), { id: B, title: "B" });
  // A newer row of one replaces the kept one.
  kept.take("draft:x", [[A, { id: A, title: "A, renamed" }]]);
  assert.equal(kept.get(A).title, "A, renamed");
  // Another draft (another thread's composer, a queued message edited in place): everything kept is let go.
  kept.take("draft:y", []);
  assert.equal(kept.get(A), undefined);
  assert.equal(kept.size, 0);
  // M7: at most the cap, the longest unseen going first; one seen again is kept.
  assert.equal(R.KEPT_ROWS_MOST, 64);
  const small = R.keptRows(3);
  small.take("k", [["t1", { id: "t1" }], ["t2", { id: "t2" }], ["t3", { id: "t3" }]]);
  small.take("k", [["t1", { id: "t1" }]]);
  small.take("k", [["t4", { id: "t4" }]]);
  assert.equal(small.size, 3);
  assert.equal(small.get("t2"), undefined, "the longest unseen went");
  assert.ok(small.get("t1") && small.get("t3") && small.get("t4"));
});

test("M1: a queued computer use's wait line names the holder by its title, else its role, as the role comes", () => {
  const roles = new Map();
  const peekRole = (rid) => roles.get(rid);
  const holder = { id: id("thr", 4), role: id("rol", 1) };
  // Cold: the holder's role not watched yet, nor held by the copy: nothing to say yet.
  assert.equal(R.holderName(holder, undefined, peekRole), "");
  // Held elsewhere already: the copy's, at once.
  roles.set(id("rol", 1), { id: id("rol", 1), name: "workhorse" });
  assert.equal(R.holderName(holder, undefined, peekRole), "Workhorse");
  // The watched role comes: it wins over the copy's.
  assert.equal(R.holderName(holder, { id: id("rol", 1), name: "reviewer" }, peekRole), "Reviewer");
  // The holder moved to another role: the watched one (still the old role's, an effect behind) is not read.
  const moved = { ...holder, role: id("rol", 2) };
  roles.set(id("rol", 2), { id: id("rol", 2), name: "hive" });
  assert.equal(R.holderName(moved, { id: id("rol", 1), name: "reviewer" }, peekRole), "Hive");
  // A title always wins; no holder, or one with neither, says nothing.
  assert.equal(R.holderName({ ...holder, title: "Release prep" }, undefined, peekRole), "Release prep");
  assert.equal(R.holderName(null, undefined, peekRole), "");
  assert.equal(R.holderName({ id: "x" }, undefined, peekRole), "");
});

test("M1: Find opens a thread no view watches in its own project; a later press or a move made meanwhile wins", async () => {
  const opened = [];
  const leaves = new Set();
  let gen = 0;
  const shared = { next: () => ++gen, isLatest: (n) => n === gen };
  const answers = new Map();
  const opener = (o = {}) =>
    R.findThreadOpener({
      gen: shared,
      known: (t) => o.known?.get(t),
      fetch: (t) => (answers.get(t) ?? (() => Promise.resolve(null)))(),
      here: () => o.here ?? id("prj", 9),
      open: (t, project) => opened.push([t, project]),
      onLeave: (fn) => (leaves.add(fn), () => leaves.delete(fn)),
    });
  const leave = () => [...leaves].forEach((fn) => fn());
  // Watched: opened at once in its project, nothing asked.
  await opener({ known: new Map([[id("thr", 1), { id: id("thr", 1), project: id("prj", 1) }]]) })(id("thr", 1));
  assert.deepEqual(opened.at(-1), [id("thr", 1), id("prj", 1)]);
  assert.equal(gen, 0, "a watched thread takes no turn");
  // Unwatched: read (the copy's, else the hub's), then opened in its own project; the leave listener let go.
  answers.set(id("thr", 2), () => new Promise((r) => setTimeout(() => r({ id: id("thr", 2), project: id("prj", 2) }), 5)));
  await opener()(id("thr", 2));
  assert.deepEqual(opened.at(-1), [id("thr", 2), id("prj", 2)]);
  assert.equal(leaves.size, 0);
  // Known nowhere, or the read fails: this pane's project, as read at the press.
  await opener({ here: id("prj", 7) })(id("thr", 3));
  assert.deepEqual(opened.at(-1), [id("thr", 3), id("prj", 7)]);
  answers.set(id("thr", 4), () => Promise.reject(new Error("not started")));
  await opener({ here: id("prj", 8) })(id("thr", 4));
  assert.deepEqual(opened.at(-1), [id("thr", 4), id("prj", 8)]);
  // A move made while it is read: the late answer opens nothing.
  const before = opened.length;
  let release;
  answers.set(id("thr", 5), () => new Promise((r) => (release = () => r({ id: id("thr", 5), project: id("prj", 5) }))));
  const slow = opener()(id("thr", 5));
  await tick();
  leave();
  release();
  await slow;
  assert.equal(opened.length, before, "a move made meanwhile wins");
  // Two presses, from two panes: the first waits on the hub, the second lands first; the first's answer opens nothing.
  answers.set(id("thr", 6), () => new Promise((r) => (release = () => r({ id: id("thr", 6), project: id("prj", 6) }))));
  const first = opener()(id("thr", 6));
  await tick();
  answers.set(id("thr", 7), () => Promise.resolve({ id: id("thr", 7), project: id("prj", 7) }));
  await opener()(id("thr", 7));
  release();
  await first;
  assert.deepEqual(opened.slice(before), [[id("thr", 7), id("prj", 7)]], "the latest press alone");
});

// ── attach/entities.ts: an ask that did not resolve ─────────────────────────────────────────────────────────────────

const disk = new Map();
const hubThreads = new Map();
const went = [];
const leave = [];
let gate = null;
let fetched = 0;
let onFetch = null;
globalThis.__rtrRead = async (_name, _args) => ({ entities: {} });
globalThis.__rtrThe = () => ({
  row: () => undefined,
  watchRow: (kind, key, fn) => {
    setTimeout(() => fn(disk.get(`${kind}:${key}`) ?? null, false), 2);
    return () => {};
  },
  workingSetActive: true,
  fetchThreads: async (ids) => {
    fetched++;
    onFetch?.();
    if (gate) await gate;
    return ids.flatMap((i) => (hubThreads.has(i) ? [hubThreads.get(i)] : []));
  },
});
const E = await load("attach/entities", {
  "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => { x = n; }]; };",
  "../route":
    "const go = (p) => globalThis.__rtrWent.push(p), openThread = () => {}, taskPlace = () => null, place = () => ({ project: globalThis.__rtrHere }), onLeave = (fn) => (globalThis.__rtrLeave.push(fn), () => { const i = globalThis.__rtrLeave.indexOf(fn); if (i >= 0) globalThis.__rtrLeave.splice(i, 1); });",
  "../sync": "const read = (...a) => globalThis.__rtrRead(...a), the = () => globalThis.__rtrThe();",
  "./userText": "const setTitles = () => {};",
});
globalThis.__rtrWent = went;
globalThis.__rtrLeave = leave;
globalThis.__rtrHere = id("prj", 9);

test("an ask the hub does not resolve opens in its own project: its row, else its thread's, read past what is watched", async () => {
  const FAR = id("prj", 3);
  // The ask's row on the device names its thread only; the thread is another project's, asked of the hub by id.
  disk.set(`ask:${id("ask", 1)}`, { id: id("ask", 1), thread: id("thr", 1), project: "" });
  hubThreads.set(id("thr", 1), { id: id("thr", 1), project: FAR });
  await E.openEntity("ask", id("ask", 1));
  assert.deepEqual(went.at(-1), { project: FAR, screen: { kind: "needs", ask: id("ask", 1) } });
  assert.equal(fetched, 1);
  assert.equal(leave.length, 0, "the move listener let go");

  // The ask's own project wins; nothing asked of the hub.
  disk.set(`ask:${id("ask", 2)}`, { id: id("ask", 2), thread: id("thr", 1), project: id("prj", 4) });
  await E.openEntity("ask", id("ask", 2));
  assert.deepEqual(went.at(-1), { project: id("prj", 4), screen: { kind: "needs", ask: id("ask", 2) } });
  assert.equal(fetched, 1);

  // Neither known: the screen it was opened from.
  await E.openEntity("ask", id("ask", 3));
  assert.deepEqual(went.at(-1), { project: id("prj", 9), screen: { kind: "needs", ask: id("ask", 3) } });
});

test("an unresolved ask's late answer never moves a screen left meanwhile, nor overtakes a later press", async () => {
  disk.set(`ask:${id("ask", 5)}`, { id: id("ask", 5), thread: id("thr", 5) });
  hubThreads.set(id("thr", 5), { id: id("thr", 5), project: id("prj", 5) });
  // Left while the thread is asked for: nothing moves.
  const before = went.length;
  onFetch = () => {
    for (const fn of [...leave]) fn({ project: null, screen: { kind: "none" } });
  };
  await E.openEntity("ask", id("ask", 5));
  onFetch = null;
  assert.equal(went.length, before, "a move made meanwhile wins");

  // Two presses: the first waits on the hub, the second lands first; the first's answer moves nothing.
  let release;
  gate = new Promise((r) => (release = r));
  const first = E.openEntity("ask", id("ask", 5));
  await tick(20);
  gate = null;
  disk.set(`ask:${id("ask", 6)}`, { id: id("ask", 6), project: id("prj", 6) });
  await E.openEntity("ask", id("ask", 6));
  release();
  await first;
  assert.deepEqual(went.slice(before), [{ project: id("prj", 6), screen: { kind: "needs", ask: id("ask", 6) } }], "the latest press alone");
});

test("entities.ts reads the ask past the watched rows, never a bare the().row for its thread", () => {
  const ent = source("attach/entities.ts");
  const at = ent.indexOf('case "ask": {');
  assert.ok(at >= 0);
  const ask = ent.slice(at, ent.indexOf('case "routine":', at));
  assert.doesNotMatch(ask, /the\(\)\.row\("thread"/);
  assert.match(ask, /const row = await readLocalRow\(the\(\), "ask", id\);/);
  assert.match(ask, /await threadOrFetched\(the\(\), thread\)/);
  assert.match(ask, /const off = onLeave\(\(\) => void \(left = true\)\);/);
  assert.match(ask, /if \(!opens\.isLatest\(n\) \|\| left\) return;/);
  assert.match(ask, /const from = place\(\)\.project;/, "where it was opened from, read before any await");
});

// ── files/threadFile.ts: a file link whose thread no view watches ───────────────────────────────────────────────────

test("a file a thread names opens in Files on the thread's machine and folder even when no view watches the thread", async () => {
  const T_DISK = new Map([["thread:thr_disk", { id: "thr_disk", node: "nod_disk", folder: "/work/disk" }]]);
  const T_HUB = new Map([["thr_far", { id: "thr_far", node: "nod_far", folder: "/srv/far" }]]);
  globalThis.__tfFetched = [];
  globalThis.__tfThe = () => ({
    row: () => undefined,
    watchRow: (kind, key, fn) => {
      setTimeout(() => fn(T_DISK.get(`${kind}:${key}`) ?? null, false), 1);
      return () => {};
    },
    workingSetActive: true,
    fetchThreads: async (ids) => (globalThis.__tfFetched.push(ids), ids.flatMap((i) => (T_HUB.has(i) ? [T_HUB.get(i)] : []))),
    files: async () => ({ piece: { error: "not read here" } }),
  });
  const T = await load("files/threadFile", {
    "../sync": "const the = () => globalThis.__tfThe(), read = async () => { throw new Error('no'); };",
    "../review/Review": "const openReview = () => {};",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : v == null ? '' : String(v));",
    "../md/imageRef": "const SVG = 'image/svg+xml', SVG_MOST = 4 << 20, dropUrl = () => {}, fileUrl = () => 'data:';",
    "../route": "const go = (p) => (globalThis.__tfWent ??= []).push(p), place = () => ({ project: null, screen: { kind: 'none' } }), onLeave = () => () => {};",
    "../kit/Toast": "const toast = () => {}, dismissToast = () => {};",
    "../thread/besideStore": "const openBeside = (t, b) => ((globalThis.__tfBeside ??= {})[t] = b);",
  });
  globalThis.__tfWent = [];
  globalThis.__tfBeside = {};
  // On the device but watched by none: read once from the copy.
  await T.openThreadFile("thr_disk", "notes/plan.md");
  assert.deepEqual(globalThis.__tfWent.at(-1), { project: null, screen: { kind: "files", node: "nod_disk", path: "/work/disk/notes/plan.md" } });
  assert.deepEqual(globalThis.__tfFetched, [], "the copy's row first");
  // Not on the device (a working set): asked of the hub by id.
  await T.openThreadFile("thr_far", "src/main.rs");
  assert.deepEqual(globalThis.__tfWent.at(-1), { project: null, screen: { kind: "files", node: "nod_far", path: "/srv/far/src/main.rs" } });
  assert.deepEqual(globalThis.__tfFetched, [["thr_far"]]);
  // The machine its link names still wins over the thread's.
  await T.openThreadFile("thr_far", "src/lib.rs", true, { node: "nod_mac" });
  assert.deepEqual(globalThis.__tfWent.at(-1), { project: null, screen: { kind: "files", node: "nod_mac", path: "/srv/far/src/lib.rs" } });
  // Known nowhere: beside the thread, as before.
  await T.openThreadFile("thr_gone", "notes.md");
  assert.deepEqual(globalThis.__tfBeside.thr_gone, { target: { kind: "node", node: null, path: "notes.md", thread: "thr_gone" } });
  // The sync helpers take a row read by the caller, and still read the watched row without one.
  assert.equal(T.threadNode("thr_x", { node: "nod_given" }), "nod_given");
  assert.equal(T.threadFolder("thr_x", { folder: "/given" }), "/given");
  assert.deepEqual(T.filesPlaceOf("thr_x", "a.md", undefined, { node: "nod_given", folder: "/given" }), { node: "nod_given", path: "/given/a.md" });
  assert.equal(T.filesPlaceOf("thr_x", "a.md"), null, "no row watched, none given");
  // M3: an open waits on the thread's row only when it reads it: the folder places a text, a page, a binary or a
  // phone's photo in Files, and the node is the thread's unless the link names one (`null` too: the hub's say).
  assert.equal(T.needsThreadRow("shot.png", "picture", "nod_mac"), false, "a picture on the node its link names");
  assert.equal(T.needsThreadRow("deck.pdf", "pdf", null), false, "a PDF the hub places");
  assert.equal(T.needsThreadRow("clip.mp4", "video", "nod_mac"), false);
  assert.equal(T.needsThreadRow("shot.png", "picture", undefined), true, "no node named: the thread's");
  assert.equal(T.needsThreadRow("IMG_1.heic", "picture", "nod_mac"), true, "a phone's photo may open in Files");
  for (const kind of ["text", "html", "binary"]) assert.equal(T.needsThreadRow(`f.${kind}`, kind, "nod_mac"), true, `${kind}: its folder`);
  const fetchedBefore = globalThis.__tfFetched.length;
  await T.openThreadFile("thr_far", "notes/a.md", true, { node: "nod_mac" });
  assert.equal(globalThis.__tfFetched.length, fetchedBefore + 1, "a text still reads the thread's folder");
  assert.match(source("files/threadFile.ts"), /if \(thread && needsThreadRow\(path, kind, opts\.node\) && !heldThread\(thread\)\) \{/);
});

// ── asks/secretNames.ts: a secret ask's chain, walked by `parent.thread` (audit) ───────────────────────────────────

const N = await load("asks/secretNames", { "../sync": "const read = async () => ({ secrets: [] });" });

test("a secret ask's chain walks the asker's parents by parent.thread, as the copy brings each, at most 12", () => {
  const T1 = { id: "thr_1", project: null, parent: { thread: "thr_2", as: "helper" } };
  const T2 = { id: "thr_2", project: "prj_b", parent: { thread: "thr_3", as: "made" } };
  const T3 = { id: "thr_3", project: "prj_root" };
  const rows = new Map();
  const rowOf = (i) => rows.get(i);
  // Cold: only the asker's own project; its parent wanted (to be watched).
  assert.deepEqual(N.askerChain(T1, rowOf), { projects: [null], parents: ["thr_2"] });
  // The parent comes: the walk goes on, and wants the next.
  rows.set("thr_2", T2);
  assert.deepEqual(N.askerChain(T1, rowOf), { projects: [null, "prj_b"], parents: ["thr_2", "thr_3"] });
  rows.set("thr_3", T3);
  assert.deepEqual(N.askerChain(T1, rowOf), { projects: [null, "prj_b", "prj_root"], parents: ["thr_2", "thr_3"] });
  // What the chain gives `askReach`: the nearest project up it is the asker's (a helper outside projects).
  assert.equal(N.askReach({ chain: N.askerChain(T1, rowOf).projects, askProject: null, taskProject: null, scope: "project", sealed: () => false }).own, "prj_b");
  // A sealed root holds the whole chain in: read only once the walk reaches it.
  const sealedRoot = (chain) => N.askReach({ chain, askProject: null, taskProject: null, scope: "workspace", sealed: (pr) => pr === "prj_root" }).sealed;
  assert.equal(sealedRoot([null, "prj_b"]), false);
  assert.equal(sealedRoot(N.askerChain(T1, rowOf).projects), true);
  // A loop ends; no asker, none; never past the cap.
  rows.set("thr_3", { ...T3, parent: { thread: "thr_1", as: "made" } });
  rows.set("thr_1", T1);
  assert.deepEqual(N.askerChain(T1, rowOf).parents, ["thr_2", "thr_3"]);
  assert.deepEqual(N.askerChain(null, rowOf), { projects: [], parents: [] });
  const long = new Map(Array.from({ length: 20 }, (_, k) => [`t${k}`, { id: `t${k}`, project: `p${k}`, parent: { thread: `t${k + 1}` } }]));
  const deep = N.askerChain(long.get("t0"), (i) => long.get(i));
  assert.equal(deep.projects.length, N.CHAIN_MOST);
  assert.equal(deep.parents.length, N.CHAIN_MOST - 1);
  // The component watches what the walk wants, never a bare peek; the old walk read `parent` as a string.
  const part = source("asks/SecretPart.tsx");
  assert.doesNotMatch(part, /the\(\)\.row\("thread"/);
  assert.doesNotMatch(part, /str\(at\.parent\)/);
  assert.match(part, /const parentsById = useChosenThreads\(parentIds\);/);
  assert.match(part, /askerChain\(t \?\? \(\{ id: str\(props\.ask\.thread\) \} as Row\), \(id\) => parentsById\(\)\.get\(id\)\)\.projects/);
});

// ── The peeks left (audit): each one read once at a press or an arrival, or the fallback of a watched row ─────────

test("no view reads a bare the().row for a thread or a role it draws; the ones left are listed with why", () => {
  // Every `the().row("thread"|"role", …)` left in the app, by file and count. One read in a view (a memo, a JSX
  // expression) is never read again when the row comes: watch it (`useRow`, `useRowsOf`, `useChosenThreads`) instead.
  const LEFT = {
    // Toasts at a press, of rows the list pressed draws (and so watches): titles, states, projects; the project of
    // a thread a press opens beside the one on screen (`openSplit`, read in its click handlers only); and the threads
    // Settle idle's answer names (`settleIdleSaid`, read once as the hub answers the press, #41609).
    "shell/settle.tsx": 6,
    "shell/Sidebar.tsx": 1,
    "App.tsx": 1,
    // A dismissal's and a notice comment's toast, read at the press; the watched row given first where the screen has it.
    "asks/DismissAsk.tsx": 1,
    "asks/noticeDismiss.ts": 1,
    "asks/NoticeCommentBox.tsx": 1,
    // A thread picked or dropped on an ask's comment, read at that press (`addRefTo`); the asking thread is watched.
    "asks/NoteAttach.tsx": 1,
    // The fallback behind a watched row (`row ?? …`), or a press's check of the copy (`heldThread`).
    "files/threadFile.ts": 3,
    // And the second pane's project for an address it makes (`routeProject`), read only as a press, Back or an
    // effect's body goes somewhere, never in a memo or the JSX; Thread.tsx's fourth is the fallback behind its watched
    // row for a channel's old messages (`legacyChannel`, `row() ?? …`, #41155).
    "thread/Thread.tsx": 4,
    "settings/Reach.tsx": 2,
    // A steer's check at the send.
    "thread/Composer.tsx": 1,
    // A context menu's rows, built once at the press: the pressed thread row (`forThread`), and an entity chip's
    // thread behind `entityDetail`/`entityOf` (`forEntity`); the roles and the thread on screen are watched
    // (`useRows`, `useRow`).
    "kit/ContextMenuHost.tsx": 2,
  };
  const found = {};
  const walk = (dir) => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      const p = resolve(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (/\.tsx?$/.test(e.name)) {
        const n = (readFileSync(p, "utf8").match(/the\(\)\.row\("(thread|role)"/g) ?? []).length;
        if (n) found[relative(SRC, p).replaceAll("\\", "/")] = n;
      }
    }
  };
  walk(SRC);
  assert.deepEqual(found, LEFT);
  // The lineage's roles are watched: a role's name and a discussion with Hive come as the role does.
  const lineage = source("thread/Lineage.tsx");
  assert.match(lineage, /const childRoles = useRowsOf\("role", childRoleIds\);/);
  assert.match(lineage, /const roleOf = \(id: string\) => childRoleById\(\)\.get\(id\) \?\? peek\("role", id\);/);
  assert.match(lineage, /const isHive = role \? roleOf\(role\)\?\.project_role === "hive" : false;/);
});

// ── Composer.tsx and Reach.tsx ───────────────────────────────────────────────────────────────────────────────────────

test("the composer watches the threads its draft references and keeps them across a send's optimistic clear", () => {
  const composer = source("thread/Composer.tsx");
  assert.match(composer, /const refThreadIds = createMemo\(\(\) => \[\.\.\.new Set\(extras\(\)\.refs\.filter\(\(r\) => r\.kind === "thread" && r\.id\)\.map\(\(r\) => r\.id\)\)\]\.sort\(\)/);
  assert.match(composer, /const refThreadsById = useChosenThreads\(refThreadIds\);/, "watched, and on a working set asked for by id");
  // Kept per draft (`keptRows`, its behaviour tested above): let go when the draft changes, never when a send clears
  // the references.
  assert.match(composer, /const seenRefThreads = keptRows\(\);\s*createEffect\(\s*\(\) => \[draftKey\(\), refThreadsById\(\)\] as const,\s*\(\[key, rows\]\) => seenRefThreads\.take\(key, rows\),\s*\);/);
  assert.match(composer, /isAssistantThread\(\(seenRefThreads\.get\(tid\) \?\? refThreadsById\(\)\.get\(tid\) \?\? peek\("thread", tid\)\) as Row \| null \| undefined,/);
  assert.doesNotMatch(composer, /isAssistantThread\(the\(\)\.row\("thread", tid\)/);
  // The send path is untouched: both refusals still classify through `isAssistant`.
  assert.equal(composer.match(/attachReason\([a-z]+, \{ inProject: !!project, isAssistant, receiver: id \}\)/g)?.length, 2);
  assert.match(composer, /const reason = \(a: unknown\) => attachReason\(a, \{ inProject: inProject\(\), isAssistant, receiver: thread \}\);/);
});

test("useReaching no longer offers a thread's reach read from unwatched rows", () => {
  const reach = source("settings/Reach.tsx");
  const fn = reach.slice(reach.indexOf("export function useReaching()"), reach.indexOf("export function useThreadReaching("));
  assert.doesNotMatch(fn, /ofThread/);
  assert.doesNotMatch(fn, /the\(\)\.row\("thread"/);
  assert.match(fn, /return \{ ofProject, covers:/);
  assert.doesNotMatch(reach, /\breachingOf\b/, "its import gone with it");
});
