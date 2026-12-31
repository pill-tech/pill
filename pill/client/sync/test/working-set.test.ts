// A device that holds a working set (`workingSet`): the hello says `working_set` and the welcome says whether the hub
// holds one; a copy kept in the other mode is let go before the line is dialled, and a working set kept from a hub
// that no longer holds one is taken whole from nothing; rows read on demand (a page, threads by id, a thread opened
// that the copy lacks) are taken in without overwriting a newer row or moving what the copy is caught up to. Then the
// same against the real hub (the stand-in), cold and warm.

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";

import { Copy } from "../src/copy.js";
import { IdbDisk } from "../src/disk.js";
import { Engine, JOBS_KEPT_MOST, fillsWhenIdle, jobsKeptMost, threadsPageFilters, OVERVIEW2_FEATURE } from "../src/engine.js";
import type { AnyRow, ClientFrame, Row } from "../src/frames.js";
import { THREADS_PAGE_FILTERS, THREADS_PAGE_SCOPES, WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import type { ToPage } from "../src/protocol.js";
import { StandIn, until } from "./hub.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000, saveEvery: 20, locks: null };
const MEMBER = "mem_01JD0000000000000000000003";
const KEY = "hpk_0123456789abcdef0123";

const threadRow = (n: number, rev = 100 + n, more: Row = {}): Row => ({
  id: `thr_01JD000000000000000${String(n).padStart(7, "0")}`,
  project: null,
  title: `Thread ${n}`,
  state: "asleep",
  origin: { kind: "member", member: MEMBER },
  pinned: false,
  last_at: 1_794_873_600_000 + n,
  rev,
  created_rev: 10 + n,
  ...more,
});

/** One line to a played hub: the frames it hears, and what it answers. */
interface Played {
  hellos: Array<Extract<ClientFrame, { t: "hello" }>>;
  gets: Array<Extract<ClientFrame, { t: "get" }>>;
  dials: number;
}

/** In a played hub's script: the line goes here. */
const CUT = { t: "cut" };

/**
 * A hub played in this process. Each line it is dialled on (`n` from 0) is answered by `script` once the hello comes,
 * a frame per task (`CUT`: the line goes there); a `get` by `answer`. `dial` says how each dial goes.
 */
function playedHub(
  script: (n: number, hello: Extract<ClientFrame, { t: "hello" }>) => object[],
  answer: (get: Extract<ClientFrame, { t: "get" }>) => object[] = () => [],
  dial: (n: number) => "opens" | "fails" | "hangs" = () => "opens",
) {
  const played: Played = { hellos: [], gets: [], dials: 0 };
  let lines = 0;
  const socket = class {
    static readonly CONNECTING = 0;
    static readonly OPEN = 1;
    static readonly CLOSING = 2;
    static readonly CLOSED = 3;
    readyState = 0;
    binaryType = "arraybuffer";
    bufferedAmount = 0;
    onopen: ((e: unknown) => void) | null = null;
    onmessage: ((e: unknown) => void) | null = null;
    onclose: ((e: unknown) => void) | null = null;
    onerror: ((e: unknown) => void) | null = null;
    private n = lines++;
    private queue: object[] = [];
    constructor(readonly url: string) {
      played.dials = lines;
      const goes = dial(this.n);
      if (goes === "hangs") return;
      setImmediate(() => {
        if (goes === "fails") return this.close();
        this.readyState = 1;
        this.onopen?.({ type: "open" });
      });
    }
    private play(frames: object[]) {
      const start = this.queue.length === 0;
      this.queue.push(...frames);
      if (!start) return;
      const next = () => {
        const frame = this.queue.shift();
        if (!frame || this.readyState !== 1) return;
        if (frame === CUT) return this.close();
        const body = new TextEncoder().encode(JSON.stringify(frame));
        const out = new Uint8Array(body.length + 2);
        out[0] = 1;
        out.set(body, 2);
        this.onmessage?.({ data: out.buffer });
        if (this.queue.length) setImmediate(next);
      };
      setImmediate(next);
    }
    send(data: Uint8Array) {
      if (data[1] !== 0) return;
      const frame = JSON.parse(new TextDecoder().decode(data.subarray(2))) as ClientFrame;
      if (frame.t === "hello") {
        played.hellos.push(frame);
        this.play(script(this.n, frame));
      } else if (frame.t === "get") {
        played.gets.push(frame);
        this.play(answer(frame));
      }
    }
    close() {
      if (this.readyState >= 2) return;
      this.readyState = 3;
      setImmediate(() => this.onclose?.({ type: "close", code: 1000, reason: "" }));
    }
  } as unknown as typeof WebSocket;
  return { socket, played };
}

const welcome = (rev: number, workingSet: boolean) => ({
  t: "welcome",
  member: MEMBER,
  rev,
  batch_ms: 100,
  screenful: 400,
  warm_most: 64,
  version: 1,
  features: workingSet ? ["catch_up_parts", WORKING_SET_FEATURE] : ["catch_up_parts"],
  hub_key: KEY,
});

/** A whole catch-up at `rev` of these threads. */
const whole = (rev: number, threads: Row[], jobs: Row[] = []) => [
  { t: "rows", reset: ["core"], changes: [{ change: "put", row: { kind: "workspace", row: { name: "Played", rev: 1 } } }] },
  { t: "caught_up", rev, part: "core" },
  { t: "rows", reset: ["threads"], changes: threads.map((row) => ({ change: "put", row: { kind: "thread", row } })), slim: true },
  { t: "rows", reset: ["open"], changes: jobs.map((row) => ({ change: "put", row: { kind: "job", row } })) },
  { t: "caught_up", rev, part: "first" },
  { t: "caught_up", rev, part: "threads" },
  { t: "caught_up", rev },
];

function engineOn(socket: typeof WebSocket, name: string, workingSet: boolean, posted: ToPage[] = []) {
  return new Engine({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk(name), socket, post: (m) => posted.push(m), workingSet, ...quick });
}

async function caughtUp(engine: Engine) {
  await until(() => engine.caughtUp, 10_000, "caught up");
}

test("the hello says working_set only when asked; the welcome says whether the hub holds one", async () => {
  for (const [asked, holds] of [[true, true], [true, false], [false, false]] as const) {
    const { socket, played } = playedHub(() => [welcome(50, holds), ...whole(50, [threadRow(1)])]);
    const posted: ToPage[] = [];
    const engine = engineOn(socket, `ws-hello-${asked}-${holds}`, asked, posted);
    await engine.start();
    await caughtUp(engine);
    assert.equal(played.hellos[0]!.features?.includes(WORKING_SET_FEATURE), asked);
    assert.equal(engine.workingSetActive, holds);
    const last = posted.filter((m) => m.op === "status").at(-1);
    assert.equal(last?.op === "status" && last.status.workingSetActive, holds);
    engine.stop();
    await engine.saveNow();
  }
});

test("a copy kept in the other mode is let go before the line is dialled, both ways", async () => {
  const rows = Array.from({ length: 300 }, (_, n) => threadRow(n));
  // Kept with every row.
  const first = playedHub(() => [welcome(500, false), ...whole(500, rows)]);
  const a = engineOn(first.socket, "ws-mode", false);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();

  // Started with a working set: nothing of it is built on, and the hello says so.
  const second = playedHub(() => [welcome(600, true), ...whole(600, rows.slice(0, 20))]);
  const b = engineOn(second.socket, "ws-mode", true);
  await b.start();
  assert.equal(b.counts.modeReset, 1);
  await caughtUp(b);
  assert.deepEqual(second.played.hellos[0]!.have, { core: 0, open: 0, threads: 0 }, "the copy kept without a working set is not built on");
  assert.equal(b.copy.kind("thread").size, 20);
  b.stop();
  await b.saveNow();

  // Read back: the working set alone is on the device; built on with a working set.
  const third = playedHub(() => [welcome(700, true), { t: "caught_up", rev: 700, part: "core" }, { t: "caught_up", rev: 700, part: "first" }, { t: "caught_up", rev: 700, part: "threads" }, { t: "caught_up", rev: 700 }]);
  const c = engineOn(third.socket, "ws-mode", true);
  await c.start();
  assert.equal(c.counts.modeReset, 0);
  assert.equal(c.copy.kind("thread").size, 20, "the 300 rows kept before are gone from the device");
  await caughtUp(c);
  assert.deepEqual(third.played.hellos[0]!.have, { core: 600, open: 600, threads: 600 });
  c.stop();
  await c.saveNow();

  // And back to every row: the working set is let go.
  const fourth = playedHub(() => [welcome(800, false), ...whole(800, rows)]);
  const d = engineOn(fourth.socket, "ws-mode", false);
  await d.start();
  assert.equal(d.counts.modeReset, 1);
  await caughtUp(d);
  assert.deepEqual(fourth.played.hellos[0]!.have, { core: 0, open: 0, threads: 0 });
  assert.equal(d.copy.kind("thread").size, 300);
  d.stop();
  await d.saveNow();
});

test("a working set kept, from a hub that holds none, is let go and taken whole from nothing", async () => {
  const rows = Array.from({ length: 50 }, (_, n) => threadRow(n));
  const kept = playedHub(() => [welcome(500, true), ...whole(500, rows.slice(0, 10))]);
  const a = engineOn(kept.socket, "ws-legacy", true);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();

  // An older hub: the first line says no working set; the copy is let go and the next hello has nothing.
  const older = playedHub((n) => (n === 0 ? [welcome(900, false), { t: "caught_up", rev: 900, part: "core" }] : [welcome(900, false), ...whole(900, rows)]));
  const b = engineOn(older.socket, "ws-legacy", true);
  await b.start();
  await caughtUp(b);
  assert.equal(older.played.hellos.length, 2);
  assert.deepEqual(older.played.hellos[0]!.have, { core: 500, open: 500, threads: 500 });
  assert.deepEqual(older.played.hellos[1]!.have, { core: 0, open: 0, threads: 0 }, "the partial copy is never taken for every row");
  assert.equal(b.counts.modeReset, 1);
  assert.equal(b.workingSetActive, false);
  assert.equal(b.copy.kind("thread").size, 50);
  b.stop();
  await b.saveNow();

  // Read back: every row now, and not let go again by the same hub.
  const again = playedHub(() => [welcome(950, false), { t: "caught_up", rev: 950, part: "core" }, { t: "caught_up", rev: 950, part: "first" }, { t: "caught_up", rev: 950, part: "threads" }, { t: "caught_up", rev: 950 }]);
  const c = engineOn(again.socket, "ws-legacy", true);
  await c.start();
  await caughtUp(c);
  assert.equal(again.played.hellos.length, 1);
  assert.deepEqual(again.played.hellos[0]!.have, { core: 900, open: 900, threads: 900 });
  assert.equal(c.counts.modeReset, 0);
  c.stop();
  await c.saveNow();
});

test("rows read on demand never overwrite a newer row, never cut a whole one, and never move what the copy has", () => {
  const copy = new Copy();
  copy.beginCatchUp();
  copy.applyRows({ t: "rows", reset: ["threads"], changes: [{ change: "put", row: { kind: "thread", row: threadRow(1, 500, { title: "Whole" }) } }] });
  copy.caughtUp(500);
  const have = { ...copy.have };
  const page = (row: Row): AnyRow[] => [{ kind: "thread", row }];
  copy.ingest(page(threadRow(1, 400, { title: "Older" })), true);
  assert.equal(copy.get("thread", threadRow(1).id as string)?.title, "Whole", "an older row is not taken");
  copy.ingest(page(threadRow(1, 500, { title: "Cut" })), true);
  assert.equal(copy.get("thread", threadRow(1).id as string)?.title, "Whole", "a whole row is never cut again");
  assert.equal(copy.slim.has(threadRow(1).id as string), false);
  const out = copy.ingest([...page(threadRow(1, 600, { title: "Newer" })), ...page(threadRow(2, 300)), { kind: "seen", row: { member: MEMBER, row: { kind: "thread", id: threadRow(2).id as string }, seen_rev: 290, rev: 301 } }], true);
  assert.equal(copy.get("thread", threadRow(1).id as string)?.title, "Newer");
  assert.equal(copy.slim.has(threadRow(2).id as string), true, "a page's rows are held cut, and filled when opened");
  assert.equal(out.changed.size, 3);
  // Whole, at the same revision: the cut row is made whole.
  copy.ingest(page(threadRow(2, 300, { title: "Whole now" })), false);
  assert.equal(copy.slim.has(threadRow(2).id as string), false);
  assert.deepEqual(copy.have, have, "what the copy is caught up to is never moved by a page");
  // Read at a revision the copy is past: a batch after it may have taken a row away; none is taken.
  copy.ingest(page(threadRow(3, 450)), true, 499);
  assert.equal(copy.get("thread", threadRow(3).id as string), undefined, "a page older than the copy is not taken");
  // Not held, made after the copy's revision: the batch that made it brings it.
  copy.ingest(page(threadRow(4, 510, { created_rev: 505 })), true, 510);
  assert.equal(copy.get("thread", threadRow(4).id as string), undefined, "a row made after the copy's revision is not taken");
  copy.ingest(page(threadRow(5, 480, { created_rev: 470 })), true, 500);
  assert.ok(copy.get("thread", threadRow(5).id as string), "one read at the copy's revision is");
  assert.deepEqual(copy.have, have);
});

/** The device's own database, read as it is: its `meta` store. */
async function metaOf(name: string): Promise<Record<string, unknown>> {
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const open = indexedDB.open(`pill-sync:${name}`);
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
  });
  const tx = db.transaction("meta", "readonly");
  const store = tx.objectStore("meta");
  const keys = await new Promise<IDBValidKey[]>((resolve) => {
    const r = store.getAllKeys();
    r.onsuccess = () => resolve(r.result);
  });
  const out: Record<string, unknown> = {};
  for (const key of keys) {
    out[String(key)] = await new Promise((resolve) => {
      const r = store.get(key);
      r.onsuccess = () => resolve(r.result);
    });
  }
  db.close();
  return out;
}

test("a working set's revisions are kept apart, so a client from before working sets never builds on it", async () => {
  const ws = playedHub(() => [welcome(500, true), ...whole(500, [threadRow(1)])]);
  const a = engineOn(ws.socket, "ws-rollback", true);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();
  const kept = await metaOf("ws-rollback");
  assert.equal(kept.have, undefined, "no `have` an older client would read");
  assert.equal((kept.wsHave as { threads: number }).threads, 500);
  assert.equal(kept.partial, true);

  const full = playedHub(() => [welcome(600, false), ...whole(600, [threadRow(1), threadRow(2)])]);
  const b = engineOn(full.socket, "ws-rollback", false);
  await b.start();
  await caughtUp(b);
  b.stop();
  await b.saveNow();
  const after = await metaOf("ws-rollback");
  assert.equal((after.have as { threads: number }).threads, 600);
  assert.equal(after.wsHave, undefined);
  assert.equal(after.partial, false);
});

test("a working set grown past its bound is taken afresh at the start; a copy of every row is compacted when the hub holds working sets", async () => {
  const many = Array.from({ length: 1_600 }, (_, n) => threadRow(n));
  // Grown: a working set of 20 threads, grown by batches to 1,600 (past twice what it started from, and 1,500).
  const grown = playedHub(() => [
    welcome(500, true),
    ...whole(500, many.slice(0, 20)),
    { t: "rows", from: 500, to: 501, changes: many.slice(20).map((row) => ({ change: "put", row: { kind: "thread", row: { ...row, rev: 501 } } })) },
  ]);
  const a = engineOn(grown.socket, "ws-grown", true);
  await a.start();
  await caughtUp(a);
  await until(() => a.copy.have.threads === 501, 5_000, "the batch");
  a.stop();
  await a.saveNow();
  const again = playedHub(() => [welcome(600, true), ...whole(600, many.slice(0, 20))]);
  const b = engineOn(again.socket, "ws-grown", true);
  await b.start();
  assert.equal(b.counts.modeReset, 1);
  await caughtUp(b);
  assert.deepEqual(again.played.hellos[0]!.have, { core: 0, open: 0, threads: 0 });
  assert.equal(b.copy.kind("thread").size, 20);
  b.stop();
  await b.saveNow();

  // Every row, kept from a hub without working sets; the hub upgrades.
  const older = playedHub(() => [welcome(500, false), ...whole(500, many)]);
  const c = engineOn(older.socket, "ws-upgrade", true);
  await c.start();
  await caughtUp(c);
  assert.equal(c.workingSetActive, false);
  c.stop();
  await c.saveNow();
  const upgraded = playedHub((n) => (n === 0 ? [welcome(700, true), { t: "caught_up", rev: 700, part: "core" }] : [welcome(700, true), ...whole(700, many.slice(0, 30))]));
  const d = engineOn(upgraded.socket, "ws-upgrade", true);
  await d.start();
  await caughtUp(d);
  assert.equal(upgraded.played.hellos.length, 2);
  assert.deepEqual(upgraded.played.hellos[0]!.have, { core: 500, open: 500, threads: 500 });
  assert.deepEqual(upgraded.played.hellos[1]!.have, { core: 0, open: 0, threads: 0 }, "compacted: taken as a working set from nothing");
  assert.equal(d.counts.modeReset, 1);
  assert.equal(d.workingSetActive, true);
  assert.equal(d.copy.kind("thread").size, 30);
  d.stop();
  await d.saveNow();
});

test("a working set that is large from the start is not taken afresh: its bound is twice what it started from", async () => {
  const many = Array.from({ length: 1_600 }, (_, n) => threadRow(n));
  const first = playedHub(() => [welcome(500, true), ...whole(500, many)]);
  const a = engineOn(first.socket, "ws-large", true);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();
  assert.equal((await metaOf("ws-large")).wsSeedThreads, 1_600);
  const again = playedHub(() => [welcome(600, true), { t: "caught_up", rev: 600, part: "core" }, { t: "caught_up", rev: 600, part: "first" }, { t: "caught_up", rev: 600, part: "threads" }, { t: "caught_up", rev: 600 }]);
  const b = engineOn(again.socket, "ws-large", true);
  await b.start();
  assert.equal(b.counts.modeReset, 0, "1,600 is under twice 1,600");
  await caughtUp(b);
  assert.deepEqual(again.played.hellos[0]!.have, { core: 500, open: 500, threads: 500 });
  b.stop();
  await b.saveNow();
});

test("a copy kept by a client from before working sets after a rollback (both revisions kept) is every row again", async () => {
  const ws = playedHub(() => [welcome(500, true), ...whole(500, [threadRow(1)])]);
  const a = engineOn(ws.socket, "ws-reupgrade", true);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();
  assert.equal((await new IdbDisk("ws-reupgrade").loadFirst())?.partial, true);
  // The older client wrote `have` over a copy of every row; `wsHave` and `partial` it never knew stay.
  const meta = await metaOf("ws-reupgrade");
  const db = await new Promise<IDBDatabase>((resolve) => {
    const open = indexedDB.open("pill-sync:ws-reupgrade");
    open.onsuccess = () => resolve(open.result);
  });
  await new Promise<void>((resolve) => {
    const tx = db.transaction("meta", "readwrite");
    tx.objectStore("meta").put({ ...(meta.wsHave as object), threads: 700, core: 700, open: 700 }, "have");
    tx.oncomplete = () => resolve();
  });
  db.close();
  const read = await new IdbDisk("ws-reupgrade").loadFirst();
  assert.equal(read?.partial, false, "built on as every row");
  assert.equal(read?.have.threads, 700, "by the revisions the older client kept");
});

test("a page read before a batch that took its row away, or holding a row made after the copy's revision, is not taken", async () => {
  const gone = "ntc_01JD0000000000000000000031";
  const notice = (id: string, rev: number, created: number) => ({ id, from: { kind: "hub" }, text: "A notice.", at: 7, rev, created_rev: created });
  let pageRev = 900;
  let rows: object[] = [];
  const answer = (get: Extract<ClientFrame, { t: "get" }>) => [{ t: get.what === "items_page" ? "items_page" : "notices_page", req: get.req, rev: pageRev, rows, total: rows.length, has_more: false }];
  const { socket } = playedHub(
    () => [
      welcome(900, true),
      ...whole(900, [threadRow(1)]),
      // Dismissed after the page below was read: the batch says it went, and comes first.
      { t: "rows", from: 900, to: 901, changes: [{ change: "gone", row: { kind: "notice", id: gone }, rev: 901 }] },
    ],
    answer,
  );
  const local = await startLocal({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk("ws-stale-page"), socket, workingSet: true, ...quick });
  try {
    await until(() => local.engine.caughtUp && local.engine.copy.have.open === 901, 5_000, "the batch");
    rows = [{ kind: "notice", row: notice(gone, 850, 850) }];
    const stale = await local.pill.noticesPage({});
    assert.equal(stale.rows.length, 1, "the caller is told what the page held");
    assert.equal(stale.held, false, "and that the copy did not take it");
    assert.equal(local.engine.copy.get("notice", gone), undefined, "a row the batch took away never comes back");
    pageRev = 905;
    rows = [{ kind: "notice", row: notice("ntc_01JD0000000000000000000032", 903, 903) }];
    await local.pill.noticesPage({});
    assert.equal(local.engine.copy.get("notice", "ntc_01JD0000000000000000000032"), undefined, "made after the copy's revision: its batch brings it");
    rows = [{ kind: "notice", row: notice("ntc_01JD0000000000000000000033", 880, 880) }];
    assert.equal((await local.pill.noticesPage({})).held, true);
    assert.ok(local.engine.copy.get("notice", "ntc_01JD0000000000000000000033"), "read at or after the copy's revision, made before it: taken");
    // Items, the same way.
    rows = [{ kind: "item", row: { id: "itm_01JD0000000000000000000041", project: null, title: "An item", rank: "000001", state: "open", rev: 700, created_rev: 700 } }];
    pageRev = 901;
    const items = await local.pill.itemsPage({ project: "prj_01JD0000000000000000000002" });
    assert.equal(items.total, 1);
    assert.ok(local.engine.copy.get("item", "itm_01JD0000000000000000000041"));
  } finally {
    await local.close();
  }
});

test("pages, threads by id and a thread opened that the copy lacks are asked for and taken into the copy", async () => {
  const pageRows = [threadRow(10, 50), threadRow(11, 51)];
  const answer = (get: Extract<ClientFrame, { t: "get" }>) => {
    if (get.what === "threads_page") return [{ t: "threads_page", req: get.req, rev: 900, rows: pageRows.map((row) => ({ kind: "thread", row })), total: 2, has_more: false }];
    if (get.what === "notices_page") {
      const notice = { id: "ntc_01JD0000000000000000000020", from: { kind: "thread", thread: threadRow(12).id }, text: "Ready.", at: 5, rev: 60, created_rev: 60 };
      return [{ t: "notices_page", req: get.req, rev: 900, rows: [{ kind: "notice", row: notice }, { kind: "thread", row: threadRow(12, 52) }], total: 9, has_more: true, next_cursor: "[5,60,\"ntc_01JD0000000000000000000020\"]" }];
    }
    if (get.what === "items_page") return [{ t: "items_page", req: get.req, rev: 900, rows: [{ kind: "item", row: { id: "itm_01JD0000000000000000000040", project: "prj_01JD0000000000000000000002", title: "Wire it", rank: "000001", state: "open", rev: 80, created_rev: 80 } }], total: 1, has_more: false }];
    if (get.what === "items") return [{ t: "got", req: get.req, rev: 900, rows: [{ kind: "item", row: { id: get.items[0], project: null, title: "By id", rank: "000002", state: "open", rev: 81, created_rev: 81 } }, { kind: "item_thing", row: { item: get.items[0], thing: "thg_01JD0000000000000000000050", relation: "about", rev: 82, created_rev: 82 } }] }];
    if (get.what === "threads") return [{ t: "got", req: get.req, rev: 900, rows: get.threads.map((id) => ({ kind: "thread", row: { ...threadRow(Number(id.slice(-7))), id, rev: 70 } })) }];
    return [{ t: "failed", req: get.req, reason: "not played" }];
  };
  const { socket, played } = playedHub(() => [welcome(900, true), ...whole(900, [threadRow(1)])], answer);
  const local = await startLocal({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk("ws-pages"), socket, workingSet: true, ...quick });
  try {
    await caughtUp(local.engine);
    await until(() => local.pill.workingSetActive, 5_000, "the page hears the working set");
    const threads = await local.pill.threadsPage({ project: "prj_01JD0000000000000000000002", bucket: "settled", limit: 500 });
    assert.equal(threads.total, 2);
    assert.equal(threads.hasMore, false);
    assert.equal(threads.nextCursor, null);
    assert.ok(local.engine.copy.get("thread", threadRow(10).id as string), "a page's rows are taken into the copy");
    const sent = played.gets.find((g) => g.what === "threads_page");
    assert.deepEqual(sent, { t: "get", req: sent!.req, what: "threads_page", project: "prj_01JD0000000000000000000002", bucket: "settled", limit: 500 });

    const notices = await local.pill.noticesPage({ homeOnly: true });
    assert.equal(notices.nextCursor, "[5,60,\"ntc_01JD0000000000000000000020\"]");
    assert.ok(local.engine.copy.get("notice", "ntc_01JD0000000000000000000020"));
    assert.ok(local.engine.copy.get("thread", threadRow(12).id as string), "with its poster");
    assert.equal(local.engine.copy.have.threads, 900, "and what the copy has stands");

    const items = await local.pill.itemsPage({ project: "prj_01JD0000000000000000000002", outcome: "out_01JD0000000000000000000021", limit: 20 });
    assert.equal(items.total, 1);
    assert.ok(local.engine.copy.get("item", "itm_01JD0000000000000000000040"), "a page of items is taken into the copy");
    assert.deepEqual(played.gets.find((g) => g.what === "items_page"), { t: "get", req: played.gets.find((g) => g.what === "items_page")!.req, what: "items_page", project: "prj_01JD0000000000000000000002", outcome: "out_01JD0000000000000000000021", limit: 20 });

    const byId = await local.pill.fetchItems(["itm_01JD0000000000000000000045"]);
    assert.equal(byId.length, 2);
    assert.ok(local.engine.copy.get("item", "itm_01JD0000000000000000000045"), "items by id are taken into the copy");
    assert.equal(local.engine.copy.kind("item_thing").size, 1, "with their links");
    assert.deepEqual(played.gets.find((g) => g.what === "items"), { t: "get", req: played.gets.find((g) => g.what === "items")!.req, what: "items", items: ["itm_01JD0000000000000000000045"] });

    const fetched = await local.pill.fetchThreads([threadRow(13).id as string]);
    assert.equal(fetched.length, 1);
    assert.equal(local.engine.copy.get("thread", threadRow(13).id as string)?.rev, 70);

    // Opened, not held: asked for by id once, however often it is watched.
    const missing = threadRow(14).id as string;
    const stops = [local.pill.watchThread(missing, () => {}), local.pill.watchThread(missing, () => {})];
    await until(() => local.engine.copy.get("thread", missing) !== undefined, 5_000, "the thread opened is taken in");
    assert.equal(played.gets.filter((g) => g.what === "threads" && g.threads.includes(missing)).length, 1);
    for (const s of stops) s.stop();
  } finally {
    await local.close();
  }
});

test("a page's rows reach a watched list before its answer: a row it settled never stands where it was as the answer lands", async () => {
  // The member opens Settled a moment after another device (or an agent) settled a thread: the page gives the thread,
  // settled, before its change reaches the device. Answered first, a screen counting from the page (`foldCount`) would
  // see the page's id held still in play and take it as restored, its fold closing for that moment.
  const settledRow = threadRow(20, 950, { state: "archived" });
  const answer = (get: Extract<ClientFrame, { t: "get" }>) => {
    if (get.what === "threads_page") return [{ t: "threads_page", req: get.req, rev: 950, rows: [{ kind: "thread", row: settledRow }], total: 1, has_more: false }];
    if (get.what === "threads") return [{ t: "got", req: get.req, rev: 950, rows: get.threads.map((id) => ({ kind: "thread", row: { ...threadRow(21, 951, { state: "archived" }), id } })) }];
    return [{ t: "failed", req: get.req, reason: "not played" }];
  };
  const { socket } = playedHub(() => [welcome(900, true), ...whole(900, [threadRow(1), threadRow(20, 120), threadRow(21, 121)])], answer);
  const local = await startLocal({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk("ws-page-order"), socket, workingSet: true, ...quick });
  try {
    await caughtUp(local.engine);
    await until(() => local.pill.workingSetActive, 5_000, "the page hears the working set");
    const spec = { kind: "thread", order: [{ field: "last_at", desc: true }, { field: "created_rev", desc: true }] };
    const fields = ["state"];
    const stateOf = (id: unknown) => local.pill.picks(spec, fields)?.picked[id as string]?.state;
    const stop = local.pill.watchPicks(spec, fields, () => {});
    try {
      await until(() => stateOf(settledRow.id) === "asleep", 5_000, "the list holds it in play");
      const page = await local.pill.threadsPage({ bucket: "settled", homeOnly: true });
      assert.equal(page.held, true);
      assert.equal(stateOf(settledRow.id), "archived", "the list says it settled as the answer lands, not a moment after");
      // Threads by id, the same way.
      const byId = threadRow(21).id as string;
      assert.equal(stateOf(byId), "asleep");
      await local.pill.fetchThreads([byId]);
      assert.equal(stateOf(byId), "archived", "a row read by id reaches the list before its answer");
    } finally {
      stop();
    }
  } finally {
    await local.close();
  }
});

test("a page's filters go only to a hub that narrows pages, snake_case and only when given; the status says it", async () => {
  for (const narrows of [true, false]) {
    const answer = (get: Extract<ClientFrame, { t: "get" }>) =>
      get.what === "threads_page" ? [{ t: "threads_page", req: get.req, rev: 900, rows: [], total: 0, has_more: false }] : [{ t: "failed", req: get.req, reason: "not played" }];
    const greet = { ...welcome(900, true), features: ["catch_up_parts", WORKING_SET_FEATURE, ...(narrows ? [THREADS_PAGE_FILTERS] : [])] };
    const { socket, played } = playedHub(() => [greet, ...whole(900, [threadRow(1)])], answer);
    const local = await startLocal({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk(`ws-filters-${narrows}`), socket, workingSet: true, ...quick });
    try {
      await caughtUp(local.engine);
      await until(() => local.pill.workingSetActive, 5_000, "the page hears the working set");
      assert.ok(played.hellos[0]!.features?.includes(THREADS_PAGE_FILTERS), "the hello says it");
      assert.equal(local.pill.threadsPageFilters, narrows);
      assert.equal(local.pill.status.threadsPageFilters, narrows);
      await local.pill.threadsPage({ homeOnly: true, bucket: "listed", query: "Launch plan", hiddenHub: false, contact: "ctc_01JD0000000000000000000023", channel: "telegram", routine: "rtn_01JD0000000000000000000024", originThread: "thr_01JD0000000000000000000001" });
      await local.pill.threadsPage({ homeOnly: true, bucket: "agent" });
      const [filtered, plain] = played.gets.filter((g) => g.what === "threads_page");
      assert.deepEqual(filtered, {
        t: "get",
        req: filtered!.req,
        what: "threads_page",
        home_only: true,
        bucket: "listed",
        query: "Launch plan",
        hidden_hub: false,
        contact: "ctc_01JD0000000000000000000023",
        channel: "telegram",
        routine: "rtn_01JD0000000000000000000024",
        origin_thread: "thr_01JD0000000000000000000001",
      });
      assert.deepEqual(plain, { t: "get", req: plain!.req, what: "threads_page", home_only: true, bucket: "agent" }, "none given, none sent");
    } finally {
      await local.close();
    }
  }
  assert.deepEqual(threadsPageFilters({ hiddenHub: true, query: "" }), { query: "", hidden_hub: true });
  assert.deepEqual(threadsPageFilters({ project: "prj_1" }), {});
});

test("a page's scopes go only as asked, snake_case; the status says a hub scopes pages only when it said so", async () => {
  // A hub of S3c says `threads_page_filters` alone: it reads no scope, so the screen never trusts one there.
  for (const scopes of [true, false]) {
    const answer = (get: Extract<ClientFrame, { t: "get" }>) =>
      get.what === "threads_page" ? [{ t: "threads_page", req: get.req, rev: 900, rows: [], total: 0, has_more: false }] : [{ t: "failed", req: get.req, reason: "not played" }];
    const greet = { ...welcome(900, true), features: ["catch_up_parts", WORKING_SET_FEATURE, THREADS_PAGE_FILTERS, ...(scopes ? [THREADS_PAGE_SCOPES] : [])] };
    const { socket, played } = playedHub(() => [greet, ...whole(900, [threadRow(1)])], answer);
    const local = await startLocal({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk(`ws-scopes-${scopes}`), socket, workingSet: true, ...quick });
    try {
      await caughtUp(local.engine);
      await until(() => local.pill.workingSetActive, 5_000, "the page hears the working set");
      assert.ok(played.hellos[0]!.features?.includes(THREADS_PAGE_SCOPES), "the hello says it");
      assert.equal(local.pill.threadsPageFilters, true);
      assert.equal(local.pill.threadsPageScopes, scopes);
      assert.equal(local.pill.status.threadsPageScopes, scopes);
      await local.pill.threadsPage({ project: "prj_01JD0000000000000000000002", bucket: "agent", hiddenHub: true, outcome: "out_01JD0000000000000000000021" });
      await local.pill.threadsPage({ project: "prj_01JD0000000000000000000002", bucket: "settled", query: "plan", searchKind: "discussions" });
      const [outcome, kind] = played.gets.filter((g) => g.what === "threads_page");
      assert.deepEqual(outcome, {
        t: "get",
        req: outcome!.req,
        what: "threads_page",
        project: "prj_01JD0000000000000000000002",
        bucket: "agent",
        outcome: "out_01JD0000000000000000000021",
        hidden_hub: true,
      });
      assert.deepEqual(kind, { t: "get", req: kind!.req, what: "threads_page", project: "prj_01JD0000000000000000000002", bucket: "settled", query: "plan", search_kind: "discussions" });
    } finally {
      await local.close();
    }
  }
  assert.deepEqual(threadsPageFilters({ outcome: "out_1", searchKind: "threads" }), { outcome: "out_1", search_kind: "threads" });
  assert.deepEqual(threadsPageFilters({ project: "prj_1", bucket: "agent" }), {}, "none given, none sent");
});

test("a working set from the real hub: cold, pages, a thread opened, warm, and every row again without it", async () => {
  const hub = await StandIn.start();
  try {
    const world = await hub.ask("world", { threads: 2_000, items: 40, outcomes: 10, asks: 10 });
    const projects = world.projects as string[];
    const copy = await hub.ask("copy");
    const all = (copy.rows.threads as Array<{ kind: string; row: Row }>).filter((r) => r.kind === "thread").map((r) => r.row);
    const elsewhere = all.filter((t) => t.project === projects[1] && (t.origin as Row).kind === "member").map((t) => t.id as string);
    const archived = elsewhere.slice(0, 30);
    for (const thread of archived) await hub.cmd("thread.archive", { thread });

    const disk = () => new IdbDisk("ws-real");
    const cold = await startLocal({ url: hub.url, token: hub.token, project: projects[0], disk: disk(), workingSet: true, ...quick });
    let held = 0;
    try {
      await caughtUp(cold.engine);
      assert.equal(cold.engine.workingSetActive, true);
      held = cold.engine.copy.kind("thread").size;
      assert.ok(held < all.length / 2, `a working set: ${held} of ${all.length} threads`);
      for (const thread of archived) assert.equal(cold.engine.copy.get("thread", thread), undefined, "an archived discussion nothing names is left out");
      const inOther = [...cold.engine.copy.kind("thread").values()].filter((t) => t.project === projects[1] && t.state !== "archived").length;
      assert.ok(inOther <= 25 + 10, `another place's discussions are bounded: ${inOther}`);

      // Its archived discussions, a page at a time.
      const first = await cold.pill.threadsPage({ project: projects[1], bucket: "settled", limit: 20 });
      assert.equal(first.total, 30);
      assert.equal(first.hasMore, true);
      const second = await cold.pill.threadsPage({ project: projects[1], bucket: "settled", after: first.nextCursor!, limit: 20 });
      assert.equal(second.hasMore, false);
      const paged = [...first.rows, ...second.rows].filter((r) => r.kind === "thread").map((r) => r.row.id as string);
      assert.deepEqual([...new Set(paged)].sort(), [...archived].sort());
      for (const thread of archived) assert.ok(cold.engine.copy.get("thread", thread), "taken into the copy");

      // Narrowed by a title's words, case aside (`threads_page_filters`).
      await until(() => cold.pill.threadsPageFilters, 5_000, "the hub narrows pages");
      const title = String(cold.engine.copy.get("thread", archived[0]!)?.title ?? "");
      const narrowed = await cold.pill.threadsPage({ project: projects[1], bucket: "settled", query: title.toUpperCase(), limit: 50 });
      const hits = narrowed.rows.filter((r) => r.kind === "thread").map((r) => r.row);
      assert.ok(narrowed.total >= 1 && hits.some((t) => t.id === archived[0]), `the titled thread is found: ${narrowed.total}`);
      assert.ok(hits.every((t) => String(t.title).toLowerCase().includes(title.toLowerCase())), "every hit holds the words");
      await assert.rejects(cold.pill.threadsPage({ project: projects[1], query: "x".repeat(501) }), "a query past 500 characters is refused");

      // One left out, opened: asked for by itself.
      const notHeld = elsewhere.find((t) => cold.engine.copy.get("thread", t) === undefined);
      if (notHeld) {
        const watch = cold.pill.watchThread(notHeld, () => {});
        await until(() => cold.engine.copy.get("thread", notHeld) !== undefined, 10_000, "the thread opened");
        watch.stop();
      }
      const fetched = await cold.pill.fetchThreads([all[all.length - 1]!.id as string]);
      assert.equal(fetched.length, 1);
      await cold.engine.saveNow();
    } finally {
      await cold.close();
    }

    // Warm: built on, nothing let go, and the rows paged in kept.
    await hub.cmd("thread.rename", { thread: archived[0]!, title: "Renamed while away" });
    const warm = await startLocal({ url: hub.url, token: hub.token, project: projects[0], disk: disk(), workingSet: true, offline: true, ...quick });
    try {
      assert.equal(warm.engine.counts.modeReset, 0);
      assert.ok(warm.engine.copy.have.threads > 0);
      warm.engine.handle({ op: "online" });
      await caughtUp(warm.engine);
      assert.equal(warm.engine.copy.resets, 0, "nothing sent whole");
      assert.equal(warm.engine.copy.get("thread", archived[0]!)?.title, "Renamed while away", "a row held is never left stale");
      assert.ok(warm.engine.copy.kind("thread").size >= held + 30);
    } finally {
      await warm.close();
    }

    // Without a working set: the copy is let go, and every row comes.
    const full = await startLocal({ url: hub.url, token: hub.token, project: projects[0], disk: disk(), ...quick });
    try {
      assert.equal(full.engine.counts.modeReset, 1);
      await caughtUp(full.engine);
      assert.equal(full.engine.workingSetActive, false);
      assert.equal(full.engine.copy.kind("thread").size, all.length);
    } finally {
      await full.close();
    }
  } finally {
    await hub.stop();
  }
});

// ---------------------------------------------------------------------- jobs

const jobRow = (n: number, thread: number, rev = 50 + (n % 400), more: Row = {}): Row => ({
  id: `job_01JD000000000000000${String(n).padStart(7, "0")}`,
  thread: threadRow(thread).id!,
  command: `cargo test ${n}`,
  state: "done",
  at: 1_794_873_600_000 + n,
  rev,
  created_rev: rev,
  ...more,
});
const jobId = (n: number) => jobRow(n, 0).id as string;

/** A welcome from a hub that bounds a working set's jobs (`working_set_jobs`). */
const welcomeJobs = (rev: number) => ({ ...welcome(rev, true), features: ["catch_up_parts", WORKING_SET_FEATURE, WORKING_SET_JOBS_FEATURE] });
/** A catch-up with nothing to say. */
const nothing = (rev: number) => [...(["core", "first", "threads"] as const).map((part) => ({ t: "caught_up", rev, part })), { t: "caught_up", rev }];

/** The device's own database, changed as it is. */
async function onDevice(name: string, change: (tx: IDBTransaction) => void): Promise<void> {
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const open = indexedDB.open(`pill-sync:${name}`);
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
  });
  await new Promise<void>((resolve, reject) => {
    const tx = db.transaction(["base", "rows", "meta", "outbox"], "readwrite");
    tx.oncomplete = () => resolve();
    tx.onabort = () => reject(tx.error);
    change(tx);
  });
  db.close();
}

/** A disk that counts its second reads. */
class CountsRest extends IdbDisk {
  rests = 0;
  override loadRest() {
    this.rests++;
    return super.loadRest();
  }
}

/** What a client from before `working_set_jobs` left: a working set grown to every thread that ran and every job made. */
async function keptBefore(name: string, threads: number, jobs: number): Promise<void> {
  const hub = playedHub(() => [welcome(500, true), ...whole(500, Array.from({ length: threads }, (_, n) => threadRow(n, 100)), Array.from({ length: jobs }, (_, n) => jobRow(n, n % threads)))]);
  const engine = engineOn(hub.socket, name, true);
  await engine.start();
  await caughtUp(engine);
  engine.stop();
  await engine.saveNow();
  await onDevice(name, (tx) => {
    for (const key of ["wsJobsBounded", "wsSeedJobs", "jobsKept"]) tx.objectStore("meta").delete(key);
    tx.objectStore("outbox").put({ n: 1, id: "cmd_01JD0000000000000000000001", name: "thread.rename", args: { thread: threadRow(1).id!, title: "Kept" }, made: 1 }, 1);
  });
}

test("a device bloated before jobs were bounded never reads the rest, is taken afresh once, and does not loop", async () => {
  const name = "ws-jobs-bloated";
  await keptBefore(name, 1_600, 3_000);
  const bounded = whole(600, [threadRow(1), threadRow(2)], [jobRow(1, 1)]);
  const hub = playedHub((n, hello) => [welcomeJobs(600), ...(hello.have!.threads === 0 ? bounded : nothing(600))]);
  const disk = new CountsRest(name);
  const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: () => {}, workingSet: true, ...quick });
  await engine.start();
  assert.equal(disk.rests, 0, "the jobs kept, every one ever made, are never read");
  assert.equal(engine.copy.kind("thread").size, 1_600, "what a first screen draws is, until the hub answers");
  assert.equal(engine.copy.kind("job").size, 0);
  await caughtUp(engine);
  assert.deepEqual(hub.played.hellos.map((h) => h.have), [{ core: 0, open: 0, threads: 500 }, { core: 0, open: 0, threads: 0 }], "let go and taken afresh, once");
  assert.equal(engine.counts.modeReset, 1);
  assert.equal(engine.copy.kind("thread").size, 2);
  assert.equal(engine.copy.kind("job").size, 1);
  assert.ok(engine.stats().waiting === 1, "the command waiting on the device stands");
  // New lines, one after another: none takes it afresh again.
  for (let n = 0; n < 3; n++) {
    const welcomes = engine.welcomes;
    engine.line.restart("a new line");
    await until(() => engine.welcomes > welcomes && engine.caughtUp, 5_000, "the next line");
  }
  assert.equal(hub.played.hellos.length, 5);
  assert.ok(hub.played.hellos.slice(2).every((h) => h.have!.open === 600 && h.have!.threads === 600));
  assert.equal(engine.counts.modeReset, 1);
  engine.stop();
  await engine.saveNow();
  const meta = await metaOf(name);
  assert.deepEqual([meta.wsJobsBounded, meta.wsSeedJobs, meta.jobsKept, meta.wsSeedThreads], [true, 1, 1, 2]);

  // The next start is any other: all of it read, one hello, nothing let go, the command still there.
  const later = playedHub(() => [welcomeJobs(600), ...nothing(600)]);
  const next = new CountsRest(name);
  const b = new Engine({ url: "wss://hub.example.com/", token: "t", disk: next, socket: later.socket, post: () => {}, workingSet: true, ...quick });
  await b.start();
  await caughtUp(b);
  assert.equal(next.rests, 1);
  assert.equal(b.copy.kind("job").size, 1, "the 3,000 kept before are gone from the device");
  assert.deepEqual(later.played.hellos.map((h) => h.have), [{ core: 600, open: 600, threads: 600 }]);
  assert.equal(b.counts.modeReset, 0);
  assert.equal(b.stats().waiting, 1);
  b.stop();
  await b.saveNow();
});

test("a page ended before its first save starts the same way again, and no worse", async () => {
  const name = "ws-jobs-killed";
  await keptBefore(name, 1_600, 100);
  for (let launch = 0; launch < 2; launch++) {
    const hub = playedHub((_, hello) => [welcomeJobs(600), ...(hello.have!.threads === 0 ? whole(600, [threadRow(1)]) : nothing(600))]);
    const disk = new CountsRest(name);
    // Ended before any save is in: what the OS does to a page that grew too large.
    disk.save = () => new Promise<void>(() => {});
    const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: () => {}, workingSet: true, ...quick });
    await engine.start();
    await caughtUp(engine);
    assert.equal(disk.rests, 0);
    assert.equal(hub.played.hellos.length, 2, "one more line, each launch");
    // No last save, and none of its timers left: gone, as the page is.
    engine.stop(true);
  }
});

test("a small copy from before jobs were bounded is taken afresh once too; one with nothing in it yet is not", async () => {
  await keptBefore("ws-jobs-small", 10, 30);
  const hub = playedHub((_, hello) => [welcomeJobs(600), ...(hello.have!.open === 0 ? whole(600, [threadRow(1)], [jobRow(1, 1)]) : nothing(600))]);
  // Offline, so no welcome lands before the second read.
  const away = new Engine({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk("ws-jobs-small"), socket: hub.socket, post: () => {}, workingSet: true, ...quick, offline: true });
  await away.start();
  assert.equal(away.copy.kind("job").size, 30, "small: read as ever, and drawn until a hub answers");
  away.stop(true);
  const a = engineOn(hub.socket, "ws-jobs-small", true);
  await a.start();
  await caughtUp(a);
  assert.deepEqual(hub.played.hellos.map((h) => h.have!.open), [500, 0]);
  assert.equal(a.copy.kind("job").size, 1);
  a.stop();
  await a.saveNow();

  const fresh = playedHub(() => [welcomeJobs(600), ...whole(600, [threadRow(1)])]);
  const b = engineOn(fresh.socket, "ws-jobs-fresh", true);
  await b.start();
  await caughtUp(b);
  assert.equal(fresh.played.hellos.length, 1);
  assert.equal(b.counts.modeReset, 0);
  b.stop();
  await b.saveNow();
});

test("a bloated device on a hub that does not bound jobs takes the unread collections whole, once, and is not let go", async () => {
  const name = "ws-jobs-older-hub";
  await keptBefore(name, 1_600, 100);
  const jobs = Array.from({ length: 100 }, (_, n) => jobRow(n, n));
  const older = playedHub(() => [welcome(600, true), ...whole(600, Array.from({ length: 1_600 }, (_, n) => threadRow(n, 100)), jobs)]);
  const a = engineOn(older.socket, name, true);
  await a.start();
  await caughtUp(a);
  assert.deepEqual(older.played.hellos.map((h) => h.have), [{ core: 0, open: 0, threads: 500 }]);
  assert.equal(a.copy.kind("job").size, 100, "no job is missing");
  a.stop();
  await a.saveNow();
  assert.equal((await metaOf(name)).wsJobsBounded, false);
  // Known now as from such a hub: read whole and built on.
  const again = playedHub(() => [welcome(700, true), ...nothing(700)]);
  const b = engineOn(again.socket, name, true);
  await b.start();
  await caughtUp(b);
  assert.deepEqual(again.played.hellos.map((h) => h.have), [{ core: 600, open: 600, threads: 600 }]);
  assert.equal(b.copy.kind("job").size, 100);
  b.stop();
  await b.saveNow();
});

test("a copy kept from before a working set held every task stuck or on a member is taken afresh once, at the first hub that offers the page that counts them", async () => {
  const name = "ws-flagged";
  const offers = (rev: number) => ({ ...welcomeJobs(rev), features: [...welcomeJobs(rev).features, OVERVIEW2_FEATURE] });
  const stuck: Row = { ...itemRow(1, "Stuck before the hub was updated"), stuck: { reason: "Waits", by: { kind: "hub" }, at: 1 } };
  const withStuck = (rev: number) => [...whole(rev, [threadRow(1)]).slice(0, -1), { t: "rows", changes: [put("item", stuck)] }, { t: "caught_up", rev }];
  // The older hub never said the task: it is on another project, and no agent has it.
  const older = playedHub((_, hello) => [welcomeJobs(500), ...(hello.have!.open === 0 ? whole(500, [threadRow(1)]) : nothing(500))]);
  const a = engineOn(older.socket, name, true);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();
  assert.equal((await metaOf(name)).wsFlagged, false);

  // Nothing changed since, so a catch-up on what the device has would not say it.
  const hub = playedHub((_, hello) => [offers(500), ...(hello.have!.open === 0 ? withStuck(500) : nothing(500))]);
  const b = engineOn(hub.socket, name, true);
  await b.start();
  await caughtUp(b);
  assert.deepEqual(hub.played.hellos.map((h) => h.have!.open), [500, 0], "let go and taken afresh");
  assert.ok(b.copy.get("item", stuck.id as string), "the task is held");
  assert.equal(b.counts.modeReset, 1);
  for (let n = 0; n < 2; n++) {
    const welcomes = b.welcomes;
    b.line.restart("a new line");
    await until(() => b.welcomes > welcomes && b.caughtUp, 5_000, "the next line");
  }
  assert.deepEqual(hub.played.hellos.slice(2).map((h) => h.have!.open), [500, 500], "never again on this start");
  b.stop();
  await b.saveNow();
  assert.equal((await metaOf(name)).wsFlagged, true);

  const c = engineOn(hub.socket, name, true);
  await c.start();
  await caughtUp(c);
  assert.equal(hub.played.hellos.at(-1)!.have!.open, 500, "nor on the next");
  assert.equal(c.counts.modeReset, 0);
  assert.ok(c.copy.get("item", stuck.id as string));
  c.stop();
  await c.saveNow();
});

test("a new device takes its copy once from a hub that offers the page; one on a hub that does not is never taken afresh for it", async () => {
  const offers = { ...welcomeJobs(600), features: [...welcomeJobs(600).features, OVERVIEW2_FEATURE] };
  for (const [name, said] of [["ws-flagged-new", offers], ["ws-flagged-off", welcomeJobs(600)]] as const) {
    const hub = playedHub((_, hello) => [said, ...(hello.have!.open === 0 ? whole(600, [threadRow(1)]) : nothing(600))]);
    for (const opens of [[0], [0, 600]]) {
      const engine = engineOn(hub.socket, name, true);
      await engine.start();
      await caughtUp(engine);
      assert.deepEqual(hub.played.hellos.map((h) => h.have!.open), opens, name);
      assert.equal(engine.counts.modeReset, 0);
      engine.stop();
      await engine.saveNow();
    }
  }
});

test("a thread opened has its jobs asked for once a line, of a hub that said working_set_jobs alone, and taken into the copy", async () => {
  const answer = (get: Extract<ClientFrame, { t: "get" }>) => {
    if (get.what === "thread_jobs") return [{ t: "got", req: get.req, rev: 600, rows: [1, 2].map((n) => ({ kind: "job", row: { ...jobRow(n, 9), thread: get.thread } })) }];
    if (get.what === "threads") return [{ t: "got", req: get.req, rev: 600, rows: get.threads.map((id) => ({ kind: "thread", row: { ...threadRow(9), id } })) }];
    return [{ t: "failed", req: get.req, reason: "not played" }];
  };
  const old = threadRow(9).id as string;
  for (const says of [true, false]) {
    const hub = playedHub(() => [says ? welcomeJobs(600) : welcome(600, true), ...whole(600, [threadRow(1)])], answer);
    const engine = engineOn(hub.socket, `ws-jobs-ask-${says}`, true);
    const asked = () => hub.played.gets.filter((g) => g.what === "thread_jobs");
    await engine.start();
    await caughtUp(engine);
    assert.ok(hub.played.hellos[0]!.features?.includes(WORKING_SET_JOBS_FEATURE));
    engine.handle({ op: "sub", sub: 1, what: { thread: old } });
    await until(() => engine.copy.get("thread", old) !== undefined, 5_000, "the thread's row");
    if (!says) {
      assert.equal(asked().length, 0, "a hub that did not say it is never asked: it knows no such read");
      engine.stop();
      await engine.saveNow();
      continue;
    }
    await until(() => engine.copy.get("job", jobId(1)) !== undefined, 5_000, "its jobs");
    assert.deepEqual(asked(), [{ t: "get", req: asked()[0]!.req, what: "thread_jobs", thread: old }]);
    assert.equal(engine.copy.kind("job").size, 2);
    // Watched twice, closed and opened again: the batches keep them as they are.
    engine.handle({ op: "sub", sub: 2, what: { thread: old } });
    engine.handle({ op: "unsub", sub: 1 });
    engine.handle({ op: "unsub", sub: 2 });
    engine.handle({ op: "sub", sub: 3, what: { thread: old } });
    // An id the hub cannot read is never sent.
    engine.handle({ op: "sub", sub: 4, what: { thread: "thr_nonsense" } });
    await new Promise((r) => setTimeout(r, 50));
    assert.equal(asked().length, 1);
    // A new line's catch-up may have left some out: asked once more, for the thread on screen.
    const welcomes = engine.welcomes;
    engine.line.restart("a new line");
    await until(() => engine.welcomes > welcomes && asked().length === 2, 5_000, "asked on the new line");
    assert.equal(asked()[1]!.what === "thread_jobs" && (asked()[1] as { thread: string }).thread, old);
    engine.stop();
    await engine.saveNow();
  }
});

test("a thread's jobs refused, or overtaken by a catch-up on the same line, are asked for again", async () => {
  let refuse = true;
  const frames: object[] = [];
  const hub = playedHub(
    () => [welcomeJobs(600), ...whole(600, [threadRow(1)])],
    (get) => {
      if (get.what !== "thread_jobs") return [];
      if (refuse) return [{ t: "failed", req: get.req, reason: "this connection's queue is full" }];
      return [...frames.splice(0), { t: "got", req: get.req, rev: 600, rows: [{ kind: "job", row: jobRow(1, 1) }] }];
    },
  );
  const engine = engineOn(hub.socket, "ws-jobs-again", true);
  const asked = () => hub.played.gets.filter((g) => g.what === "thread_jobs").length;
  const thread = threadRow(1).id as string;
  await engine.start();
  await caughtUp(engine);
  engine.handle({ op: "sub", sub: 1, what: { thread } });
  await until(() => asked() === 1, 5_000, "asked");
  await new Promise((r) => setTimeout(r, 30));
  // Refused: opened again, asked again. This time the line falls behind first, so the answer lands in its catch-up.
  refuse = false;
  frames.push({ t: "behind", from: 600 });
  engine.handle({ op: "unsub", sub: 1 });
  engine.handle({ op: "sub", sub: 1, what: { thread } });
  await until(() => asked() === 2 && engine.copy.catching, 5_000, "behind");
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(engine.copy.kind("job").size, 0, "nothing read is taken in the middle of a catch-up");
  (engine as unknown as { frame(f: object, size: object): void }).frame({ t: "caught_up", rev: 600 }, { wire: 0, json: 0, heard: 0, readMs: 0 });
  await until(() => engine.copy.kind("job").size === 1, 5_000, "asked again once it ended, and taken");
  assert.equal(asked(), 3);
  engine.stop();
  await engine.saveNow();
});

test("a working set whose jobs grew past their bound is taken afresh at the start; warm threads are at rest", async () => {
  assert.equal(jobsKeptMost(undefined), JOBS_KEPT_MOST);
  assert.equal(jobsKeptMost(1_000), 2_000);
  const grown = playedHub(() => [
    welcomeJobs(500),
    ...whole(500, [threadRow(1)], [jobRow(0, 1)]),
    { t: "rows", from: 500, to: 501, changes: Array.from({ length: JOBS_KEPT_MOST }, (_, n) => ({ change: "put", row: { kind: "job", row: jobRow(n + 1, 1, 501) } })) },
  ]);
  const a = engineOn(grown.socket, "ws-jobs-grown", true);
  await a.start();
  await caughtUp(a);
  await until(() => a.copy.have.open === 501, 5_000, "the batch");
  a.stop();
  await a.saveNow();
  const again = playedHub(() => [welcomeJobs(600), ...whole(600, [threadRow(1)], [jobRow(0, 1)])]);
  const disk = new CountsRest("ws-jobs-grown");
  const b = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: again.socket, post: () => {}, workingSet: true, ...quick });
  await b.start();
  await caughtUp(b);
  assert.equal(disk.rests, 0);
  assert.deepEqual(again.played.hellos.map((h) => h.have), [{ core: 0, open: 0, threads: 0 }], "let go before the line was dialled");
  assert.equal(b.copy.kind("job").size, 1);
  b.stop();
  await b.saveNow();

  const worker = (state: string) => threadRow(1, 1, { state, origin: { kind: "thread", thread: threadRow(2).id! } });
  assert.deepEqual(["running", "queued", "warm", "asleep"].map((state) => fillsWhenIdle(worker(state))), [true, true, false, false]);
});

/** Told a hub's frame at once, past the line. */
const tell = (engine: Engine, frame: object) => (engine as unknown as { frame(f: object, size: object): void }).frame(frame, { wire: 0, json: 0, heard: 0, readMs: 0 });
const baseKeys = async (name: string): Promise<string[]> => {
  let keys: string[] = [];
  await onDevice(name, (tx) => {
    const r = tx.objectStore("base").getAllKeys();
    r.onsuccess = () => (keys = r.result.map(String));
  });
  return keys;
};

test("rolled back to a client from before chunks and forward again, a device takes its rows afresh rather than lack them for good", async () => {
  const name = "ws-chunks-rollback";
  const jobs = Array.from({ length: 200 }, (_, n) => jobRow(n, n % 3));
  const threads = [0, 1, 2].map((n) => threadRow(n));
  const chunked = () => new IdbDisk(name, indexedDB, { chunkChars: 2_000 });
  const on = (socket: typeof WebSocket) => new Engine({ url: "wss://hub.example.com/", token: "t", disk: chunked(), socket, post: () => {}, workingSet: true, ...quick });
  const first = playedHub(() => [welcomeJobs(500), ...whole(500, threads, jobs)]);
  const a = on(first.socket);
  await a.start();
  await caughtUp(a);
  a.stop();
  await a.saveNow();
  const chunks = (await baseKeys(name)).filter((key) => key.includes("\u0001"));
  assert.ok(chunks.length > 3);
  // The older client, started with no network: it takes away every kind it does not know, and says no revisions.
  await onDevice(name, (tx) => void chunks.forEach((key) => tx.objectStore("base").delete(key)));
  const again = playedHub((_, hello) => [welcomeJobs(500), ...(hello.have!.open === 0 ? whole(500, threads, jobs) : nothing(500))]);
  const b = on(again.socket);
  await b.start();
  await caughtUp(b);
  assert.deepEqual(again.played.hellos.map((h) => h.have), [{ core: 0, open: 0, threads: 0 }]);
  assert.equal(b.copy.kind("job").size, 200, "no job is missing");
  b.stop();
  await b.saveNow();
});

test("a thread opened between the hello and the welcome has its jobs asked for once caught up, by what this line's hub says", async () => {
  const thread = threadRow(1).id as string;
  for (const back of [false, true]) {
    const answer = (get: Extract<ClientFrame, { t: "get" }>) => (get.what === "thread_jobs" ? [{ t: "got", req: get.req, rev: 600, rows: [{ kind: "job", row: jobRow(1, 1) }] }] : [{ t: "failed", req: get.req, reason: "not played" }]);
    const hub = playedHub((n) => (n === 0 ? [welcomeJobs(600), ...whole(600, [threadRow(1)])] : []), answer);
    const engine = engineOn(hub.socket, `ws-jobs-hello-${back}`, true);
    const asked = () => hub.played.gets.filter((g) => g.what === "thread_jobs").length;
    await engine.start();
    await caughtUp(engine);
    engine.line.restart("a new line");
    await until(() => hub.played.hellos.length === 2, 5_000, "the second hello");
    assert.ok(engine.caughtUp, "still drawn as caught up");
    engine.handle({ op: "sub", sub: 1, what: { thread } });
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(asked(), 0, "not asked before the hub says what it can");
    // Welcomed: by the same hub, or one gone back to a version that knows no such read.
    for (const frame of [back ? welcome(600, true) : welcomeJobs(600), ...nothing(600)]) tell(engine, frame);
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(asked(), back ? 0 : 1);
    assert.equal(engine.copy.kind("job").size, back ? 0 : 1);
    engine.stop();
    await engine.saveNow();
  }
});

test("a thread's jobs answered but not taken are asked for again as it is opened again", async () => {
  const thread = threadRow(1).id as string;
  // Read at a revision before the copy's: none of it is taken.
  let rev = 500;
  const hub = playedHub(() => [welcomeJobs(600), ...whole(600, [threadRow(1)])], (get) => (get.what === "thread_jobs" ? [{ t: "got", req: get.req, rev, rows: [{ kind: "job", row: jobRow(1, 1) }] }] : []));
  const engine = engineOn(hub.socket, "ws-jobs-untaken", true);
  await engine.start();
  await caughtUp(engine);
  engine.handle({ op: "sub", sub: 1, what: { thread } });
  await until(() => hub.played.gets.some((g) => g.what === "thread_jobs"), 5_000, "asked");
  await new Promise((r) => setTimeout(r, 30));
  assert.equal(engine.copy.kind("job").size, 0);
  rev = 600;
  engine.handle({ op: "unsub", sub: 1 });
  engine.handle({ op: "sub", sub: 1, what: { thread } });
  await until(() => engine.copy.kind("job").size === 1, 5_000, "asked again, and taken");
  engine.stop();
  await engine.saveNow();
});

test("a copy grown past its bound, started with no network, is drawn as the device last had it, and the device keeps all it held", async () => {
  const name = "ws-grown-offline";
  const jobs = Array.from({ length: JOBS_KEPT_MOST + 1 }, (_, n) => jobRow(n, 1, 501));
  const grown = playedHub(() => [welcomeJobs(500), ...whole(500, [threadRow(1), threadRow(2)], [jobs[0]!]), { t: "rows", from: 500, to: 501, changes: jobs.map((row) => ({ change: "put", row: { kind: "job", row } })) }]);
  const a = engineOn(grown.socket, name, true);
  await a.start();
  await caughtUp(a);
  await until(() => a.copy.have.open === 501, 5_000, "the batch");
  a.stop();
  await a.saveNow();
  const before = await metaOf(name);
  assert.deepEqual([before.wsSeedJobs, before.jobsKept], [1, JOBS_KEPT_MOST + 1]);

  for (let launch = 0; launch < 2; launch++) {
    const posted: ToPage[] = [];
    const away = new Engine({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk(name), socket: grown.socket, post: (m) => posted.push(m), workingSet: true, ...quick, offline: true });
    await away.start();
    assert.equal(away.copy.kind("thread").size, 2, "its first screen is drawn");
    assert.equal(away.copy.kind("job").size, jobs.length, "and the rest");
    assert.deepEqual({ ...away.copy.have }, { core: 0, open: 0, threads: 0 }, "taken afresh all the same once the hub answers");
    const last = posted.filter((m) => m.op === "status").at(-1);
    assert.equal(last?.op === "status" && last.status.sync?.initial, false, "never said as a first sync");
    // Whatever is saved meanwhile, a tab taking over (which writes all it holds) too.
    if (launch) (away as unknown as { saveWhole: boolean }).saveWhole = true;
    (away as unknown as { memberDirty: boolean }).memberDirty = true;
    away.stop();
    await away.saveNow();
    const read = new IdbDisk(name);
    await read.loadFirst();
    assert.equal((await read.loadRest()).rows.filter(([kind]) => kind === "job").length, jobs.length, "no job is taken off the device");
    read.close();
    assert.equal((await metaOf(name)).jobsKept, jobs.length);
  }

  // The hub answers: taken afresh, in place, and bounded again.
  const again = playedHub(() => [welcomeJobs(600), ...whole(600, [threadRow(1)], [jobRow(0, 1)])]);
  const b = engineOn(again.socket, name, true);
  await b.start();
  assert.ok(b.copy.kind("thread").size > 0, "drawn until then");
  await caughtUp(b);
  assert.deepEqual(again.played.hellos.map((h) => h.have), [{ core: 0, open: 0, threads: 0 }]);
  b.stop();
  await b.saveNow();
  const c = new IdbDisk(name);
  assert.equal((await c.loadFirst())!.have.open, 600);
  assert.equal((await c.loadRest()).rows.filter(([kind]) => kind === "job").length, 1);
  c.close();
});

/** The last status the page was told. */
const statusOf = (posted: ToPage[]) => {
  const last = posted.filter((m) => m.op === "status").at(-1);
  assert.ok(last?.op === "status");
  return last.status;
};
const put = (kind: string, row: Row) => ({ change: "put", row: { kind, row } });
const itemRow = (n: number, title: string): Row => ({ id: `itm_01JD000000000000000${String(n).padStart(7, "0")}`, title, state: "open", project: null, rank: `00000${n}`, rev: 400, created_rev: 400 });
const wikiRow = (n: number, title: string): Row => ({ id: `wk_01JD000000000000000${String(n).padStart(7, "0")}`, title, slug: `page-${n}`, project: null, rev: 400, created_rev: 400 });

/** Leaves on the device a working set grown past its bound by jobs, with two tasks and a wiki page. */
async function keptGrown(name: string): Promise<number> {
  const jobs = Array.from({ length: JOBS_KEPT_MOST + 1 }, (_, n) => jobRow(n, 1, 501));
  const more = [put("item", itemRow(1, "Kept")), put("item", itemRow(2, "Kept too")), put("wiki_page", wikiRow(1, "Kept page"))];
  const hub = playedHub(() => [welcomeJobs(500), ...whole(500, [threadRow(1), threadRow(2)], [jobs[0]!]), { t: "rows", from: 500, to: 501, changes: [...jobs.map((row) => put("job", row)), ...more] }]);
  const engine = engineOn(hub.socket, name, true);
  await engine.start();
  await caughtUp(engine);
  await until(() => engine.copy.have.open === 501, 5_000, "the batch");
  engine.stop();
  await engine.saveNow();
  return jobs.length;
}

/** No hub: every dial fails. */
const NO_HUB = class {
  readyState = 0;
  binaryType = "arraybuffer";
  bufferedAmount = 0;
  onclose: ((e: unknown) => void) | null = null;
  constructor() {
    setImmediate(() => {
      this.readyState = 3;
      this.onclose?.({ type: "close", code: 1006, reason: "" });
    });
  }
  send() {}
  close() {}
} as unknown as typeof WebSocket;

test("a grown copy whose hub cannot be reached has its rest read once, its lists drawn; one the hub answers never reads it", async () => {
  const name = "ws-grown-unreached";
  const jobs = await keptGrown(name);
  const posted: ToPage[] = [];
  const disk = new CountsRest(name);
  const away = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: NO_HUB, post: (m) => posted.push(m), workingSet: true, ...quick });
  away.handle({ op: "sub", sub: 1, what: { list: { kind: "item" } } });
  await away.start();
  assert.equal(disk.rests, 0, "not read while the line is dialled");
  assert.equal(statusOf(posted).whole, false, "nor said to be");
  await until(() => statusOf(posted).whole, 5_000, "the rest read");
  assert.deepEqual([away.copy.kind("job").size, away.copy.kind("item").size, away.copy.kind("wiki_page").size], [jobs, 2, 1]);
  await until(() => JSON.stringify(posted.filter((m) => m.op === "values")).includes(itemRow(2, "").id as string), 5_000, "the list watched is drawn again");
  assert.deepEqual([statusOf(posted).caughtUp, statusOf(posted).first], [false, false]);
  // Dial after dial fails: read once.
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(disk.rests, 1);
  away.stop();
  await away.saveNow();

  // The hub answers at once: only what it sends is taken, and nothing is said whole before it is.
  const hub = playedHub(() => [welcomeJobs(600), ...whole(600, [threadRow(1)], [jobRow(0, 1)])]);
  const told: ToPage[] = [];
  const online = new CountsRest(name);
  const b = new Engine({ url: "wss://hub.example.com/", token: "t", disk: online, socket: hub.socket, post: (m) => told.push(m), workingSet: true, ...quick });
  await b.start();
  await caughtUp(b);
  assert.equal(online.rests, 0);
  assert.deepEqual(hub.played.hellos.map((h) => h.have), [{ core: 0, open: 0, threads: 0 }]);
  assert.deepEqual([b.copy.kind("job").size, b.copy.kind("item").size, b.copy.kind("wiki_page").size], [1, 0, 0]);
  const statuses = told.flatMap((m) => (m.op === "status" ? [m.status] : []));
  assert.ok(statuses.every((s) => s.whole || (!s.first && !s.caughtUp)), "a first screen is whole only once all of it is read or sent");
  assert.equal(statuses.at(-1)!.whole, true);
  b.stop();
  // The line it stops is no reason to read: all was sent.
  await b.saveNow();
  assert.equal(online.rests, 0);
});

/** A disk whose second read waits to be let on. */
class HeldRest extends CountsRest {
  letOn: () => void = () => {};
  private held = new Promise<void>((resolve) => (this.letOn = resolve));
  override async loadRest() {
    const rest = await super.loadRest();
    await this.held;
    return rest;
  }
}

test("a line that comes up while a grown copy's rest is read wins, collection by collection", async () => {
  for (const cut of [false, true]) {
    const name = `ws-grown-race-${cut}`;
    const jobs = await keptGrown(name);
    const disk = new HeldRest(name);
    const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: NO_HUB, post: () => {}, workingSet: true, ...quick, offline: true });
    const started = engine.start();
    await until(() => disk.rests === 1, 5_000, "the rest being read");
    // The hub's catch-up lands first: whole, or (`cut`) core alone before the line goes again.
    const frames = [welcomeJobs(600), ...whole(600, [threadRow(1)], [jobRow(0, 1, 600)])];
    for (const frame of cut ? frames.slice(0, 3) : frames) tell(engine, frame);
    disk.letOn();
    await started;
    assert.equal(engine.copy.kind("wiki_page").size, 0, "core was sent whole: its page there no more");
    assert.deepEqual([engine.copy.kind("job").size, engine.copy.kind("item").size], cut ? [jobs, 2] : [1, 0], "open is the hub's once it sent it, the device's until then");
    assert.deepEqual({ ...engine.copy.have }, cut ? { core: 600, open: 0, threads: 0 } : { core: 600, open: 600, threads: 600 });
    // What is saved then is what the copy holds: no row the hub no longer has comes back at the next start.
    engine.stop();
    await engine.saveNow();
    const read = new IdbDisk(name);
    const first = await read.loadFirst();
    const rest = (await read.loadRest()).rows;
    const kept = (kind: string) => rest.filter(([k]) => k === kind).length;
    assert.deepEqual([kept("wiki_page"), kept("job"), kept("item")], cut ? [0, jobs, 2] : [0, 1, 0]);
    assert.equal(first!.have.open, cut ? 0 : 600);
    read.close();
  }
});

test("a grown copy's rest that cannot be read leaves its first screen, dials no line again for it, and stays on the device", async () => {
  const name = "ws-grown-unread";
  const jobs = await keptGrown(name);
  const disk = new CountsRest(name);
  disk.loadRest = async () => {
    disk.rests++;
    throw new Error("the device did not answer");
  };
  const posted: ToPage[] = [];
  const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: NO_HUB, post: (m) => posted.push(m), workingSet: true, ...quick });
  await engine.start();
  await until(() => disk.rests === 1, 5_000, "the read that fails");
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(disk.rests, 1, "not tried at every dial");
  assert.equal(engine.copy.kind("thread").size, 2);
  assert.equal(statusOf(posted).whole, false, "said to be short of what the device holds");
  (engine as unknown as { saveWhole: boolean }).saveWhole = true;
  engine.stop();
  await engine.saveNow();
  const read = new IdbDisk(name);
  await read.loadFirst();
  assert.equal((await read.loadRest()).rows.filter(([kind]) => kind === "job").length, jobs);
  read.close();
});

test("a bloated copy with no network is its first screen alone, said to be short: its rest may be more than a phone can read", async () => {
  const name = "ws-bloated-offline";
  await keptBefore(name, 1_600, 100);
  const posted: ToPage[] = [];
  const disk = new CountsRest(name);
  const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: NO_HUB, post: (m) => posted.push(m), workingSet: true, ...quick });
  await engine.start();
  await new Promise((r) => setTimeout(r, 200));
  assert.equal(disk.rests, 0);
  assert.deepEqual([engine.copy.kind("thread").size, engine.copy.kind("job").size], [1_600, 0]);
  assert.deepEqual([statusOf(posted).ready, statusOf(posted).whole], [true, false]);
  engine.stop();
  await engine.saveNow();
});

test("a first catch-up of many jobs and threads cut short on a slow line goes on where it got to, never from nothing", async () => {
  const name = "ws-cut-short";
  const threads = Array.from({ length: 1_600 }, (_, n) => threadRow(n));
  const jobs = Array.from({ length: JOBS_KEPT_MOST + 100 }, (_, n) => jobRow(n, n % 50));
  // All but the end of it comes, then the line goes.
  const slow = playedHub(() => [welcomeJobs(600), ...whole(600, threads, jobs).slice(0, -1)]);
  const a = engineOn(slow.socket, name, true);
  await a.start();
  await until(() => a.copy.have.threads === 600, 5_000, "the thread index");
  a.stop();
  await a.saveNow();
  const meta = await metaOf(name);
  assert.deepEqual([meta.wsSeedThreads, meta.wsSeedJobs, meta.jobsKept], [1_600, undefined, jobs.length], "the index is whole; the jobs are not said to be");
  const rest = playedHub((_, hello) => [welcomeJobs(600), ...(hello.have!.threads === 600 ? [{ t: "rows", reset: ["open"], changes: jobs.map((row) => ({ change: "put", row: { kind: "job", row } })) }, ...nothing(600)] : whole(600, threads, jobs))]);
  const b = engineOn(rest.socket, name, true);
  await b.start();
  assert.equal(b.counts.modeReset, 0);
  await caughtUp(b);
  assert.deepEqual(rest.played.hellos.map((h) => h.have), [{ core: 600, open: 0, threads: 600 }]);
  assert.equal(b.copy.kind("job").size, jobs.length);
  b.stop();
  await b.saveNow();
  assert.equal((await metaOf(name)).wsSeedJobs, jobs.length);
});

test("a copy let go to be bounded forgets how large it was, though the line goes before the next is whole", async () => {
  const name = "ws-seed-shrunk";
  await keptBefore(name, 1_600, 10);
  assert.equal((await metaOf(name)).wsSeedThreads, 1_600);
  // Let go at the first welcome; the second line brings core alone, then goes.
  const hub = playedHub((n) => [welcomeJobs(600), ...(n === 0 ? [] : whole(600, [threadRow(1)]).slice(0, 2))]);
  const engine = engineOn(hub.socket, name, true);
  await engine.start();
  await until(() => hub.played.hellos.length === 2 && engine.copy.have.core === 600, 5_000, "core");
  engine.stop();
  await engine.saveNow();
  const meta = await metaOf(name);
  assert.deepEqual([meta.wsJobsBounded, meta.wsSeedThreads, meta.wsSeedJobs], [true, undefined, undefined]);
});

// ------------------------------------------- a line cut while `open` comes

const askRow = (n: number, rev = 400): Row => ({ id: `ask_01JD000000000000000${String(n).padStart(7, "0")}`, title: `Ask ${n}`, state: "open", rev, created_rev: rev });
const noticeRow = (n: number, rev = 400): Row => ({ id: `ntc_01JD000000000000000${String(n).padStart(7, "0")}`, title: `Notice ${n}`, rev, created_rev: rev });
/** A catch-up as the hub sends it: `open` begins with its asks alone, and its other rows come last. */
const inParts = (rev: number, threads: Row[], asks: Row[], rest: object[]) => [
  ...whole(rev, threads).slice(0, 3),
  { t: "rows", reset: ["open"], changes: asks.map((row) => put("ask", row)) },
  { t: "caught_up", rev, part: "first" },
  { t: "caught_up", rev, part: "threads" },
  { t: "rows", changes: rest },
  { t: "caught_up", rev },
];
/** What the device holds: how many rows of each of these kinds, and where it is. */
async function kept(name: string, ...kinds: string[]) {
  const disk = new IdbDisk(name);
  const first = await disk.loadFirst();
  const rows = [...first!.rows, ...(await disk.loadRest()).rows];
  disk.close();
  return { have: { ...first!.have }, counts: kinds.map((kind) => rows.filter(([k]) => k === kind).length), rows };
}
const OPEN_KINDS = ["ask", "job", "item", "notice"];
const sizes = (engine: Engine) => OPEN_KINDS.map((kind) => engine.copy.kind(kind).size);

/** Leaves on the device a small working set at 500: two asks, two tasks, a job and a notice. */
async function keptSmall(name: string): Promise<void> {
  const rows = [put("item", itemRow(1, "Kept")), put("item", itemRow(2, "Kept too")), put("job", jobRow(1, 1)), put("notice", noticeRow(1))];
  const hub = playedHub(() => [welcomeJobs(500), ...inParts(500, [threadRow(1)], [askRow(1), askRow(2)], rows)]);
  const engine = engineOn(hub.socket, name, true);
  await engine.start();
  await caughtUp(engine);
  engine.stop();
  await engine.saveNow();
}

test("a line cut after `open` began to come whole leaves the tasks, jobs and notices held; what the hub no longer has goes once all of it came", async () => {
  const name = "ws-open-cut";
  await keptSmall(name);
  // Every collection whole again: the asks (one of them gone), then one task as it is now, then the line goes.
  const now = [put("item", itemRow(1, "Renamed")), put("item", itemRow(3, "New"))];
  const all = inParts(600, [threadRow(1)], [askRow(1, 600)], now);
  const cut = [...all.slice(0, 6), { t: "rows", changes: now.slice(0, 1) }, CUT];
  const hub = playedHub(() => [welcomeJobs(600), ...cut], undefined, (n) => (n === 0 ? "opens" : "fails"));
  const posted: ToPage[] = [];
  const a = engineOn(hub.socket, name, true, posted);
  a.handle({ op: "sub", sub: 1, what: { list: { kind: "item" } } });
  await a.start();
  await until(() => hub.played.dials > 1, 5_000, "the line cut");
  assert.deepEqual(sizes(a), [1, 1, 2, 1], "the ask gone is gone: every ask came; the rest is as it was");
  assert.equal(a.copy.get("item", itemRow(1, "").id as string)?.title, "Renamed", "what came is the hub's");
  assert.equal(a.copy.have.open, 0, "taken whole again");
  assert.deepEqual([statusOf(posted).whole, statusOf(posted).caughtUp], [true, false]);
  const lists = posted.flatMap((m) => (m.op === "values" ? m.values.filter((v) => v.sub === 1) : []));
  // Watched before the start, it is drawn once before the device's second read: from that read on, never short.
  const drawn = lists.map((v) => (v.value as string[]).length);
  assert.ok(drawn.includes(2) && drawn.slice(drawn.indexOf(2)).every((n) => n === 2), `the list of tasks is never drawn short again: ${drawn}`);
  a.stop();
  await a.saveNow();
  const held = await kept(name, ...OPEN_KINDS);
  assert.deepEqual([held.counts, held.have], [[1, 1, 2, 1], { core: 600, open: 0, threads: 600 }]);

  // Opened again: drawn from the device, then the hub's alone once it has sent all of it.
  const rest = playedHub(() => [welcomeJobs(600), all[3]!, ...all.slice(4)]);
  const b = engineOn(rest.socket, name, true);
  await b.start();
  await caughtUp(b);
  assert.deepEqual(rest.played.hellos.map((h) => h.have), [{ core: 600, open: 0, threads: 600 }]);
  assert.deepEqual(sizes(b), [1, 0, 2, 0]);
  assert.equal(b.copy.get("item", itemRow(2, "").id as string), undefined);
  b.stop();
  await b.saveNow();
  assert.deepEqual((await kept(name, ...OPEN_KINDS)).counts, [1, 0, 2, 0], "off the device too");
});

test("a line cut after `open` began to come, while the device's second read is out: the device's rows are taken in, and go once the hub sent all", async () => {
  for (const ends of [false, true]) {
    const name = `ws-open-cut-reading-${ends}`;
    await keptSmall(name);
    const disk = new HeldRest(name);
    const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: NO_HUB, post: () => {}, workingSet: true, ...quick, offline: true });
    const started = engine.start();
    await until(() => disk.rests === 1, 5_000, "the second read");
    const frames = [welcomeJobs(600), ...inParts(600, [threadRow(1)], [askRow(1, 600)], [put("item", itemRow(1, "Renamed"))])];
    for (const frame of frames.slice(0, -1)) tell(engine, frame);
    disk.letOn();
    await started;
    assert.deepEqual(sizes(engine), [1, 1, 2, 1], "read in under what the hub sent");
    assert.equal(engine.copy.get("item", itemRow(1, "").id as string)?.title, "Renamed");
    if (ends) {
      tell(engine, frames.at(-1)!);
      assert.deepEqual(sizes(engine), [1, 0, 1, 0], "the device's rows go with the end, though read after `open` began");
    }
    engine.stop();
    await engine.saveNow();
    assert.deepEqual((await kept(name, ...OPEN_KINDS)).counts, ends ? [1, 0, 1, 0] : [1, 1, 2, 1]);
  }
});

test("a grown copy whose line is cut after `open` began to come has its rest read under what came, and the device keeps it", async () => {
  const name = "ws-grown-open-cut";
  const jobs = await keptGrown(name);
  const newer = jobRow(0, 1, 600, { state: "running" });
  const all = inParts(600, [threadRow(1)], [askRow(1, 600)], [put("job", newer)]);
  // The first line is cut before `open` ends; no other comes up.
  const hub = playedHub(() => [welcomeJobs(600), ...all.slice(0, -1), CUT], undefined, (n) => (n === 0 ? "opens" : "fails"));
  const posted: ToPage[] = [];
  const disk = new CountsRest(name);
  const a = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: (m) => posted.push(m), workingSet: true, ...quick });
  await a.start();
  await until(() => disk.rests === 1 && a.whole, 5_000, "the rest read");
  assert.deepEqual(sizes(a), [1, jobs, 2, 0]);
  assert.equal(a.copy.get("job", jobId(0))?.state, "running", "never over what the hub sent");
  assert.equal(a.copy.kind("wiki_page").size, 0, "core came whole");
  assert.equal(statusOf(posted).whole, true);
  // Not said whole between the cut and the read.
  const lines = posted.flatMap((m) => (m.op === "status" ? [m.status] : []));
  const at = lines.map((s) => s.line).lastIndexOf("open");
  assert.equal(lines[at + 1]!.whole, false, "short of the tasks and jobs the device holds");
  a.stop();
  await a.saveNow();
  const held = await kept(name, ...OPEN_KINDS);
  assert.deepEqual([held.counts, held.have.open], [[1, jobs, 2, 0], 0]);
  assert.equal(held.rows.find(([kind, key]) => kind === "job" && key === jobId(0))![2].state, "running");

  // The next line sends it all: bounded again, on the device too.
  const again = playedHub((_, hello) => [welcomeJobs(600), ...(hello.have!.core === 600 ? all.slice(3) : all)]);
  const b = engineOn(again.socket, name, true);
  await b.start();
  await caughtUp(b);
  assert.deepEqual(sizes(b), [1, 1, 0, 0]);
  b.stop();
  await b.saveNow();
  assert.deepEqual((await kept(name, ...OPEN_KINDS)).counts, [1, 1, 0, 0]);
  assert.equal((await metaOf(name)).wsSeedJobs, 1);
});

test("a grown copy cut while `open` comes holds the hub's core rows all along: `core` never goes back, though `whole` does until its rest is read", async () => {
  const name = "ws-grown-open-cut-core";
  await keptGrown(name);
  const all = inParts(600, [threadRow(1)], [askRow(1, 600)], []);
  const hub = playedHub(() => [welcomeJobs(600), ...all.slice(0, -1), CUT], undefined, (n) => (n === 0 ? "opens" : "fails"));
  const posted: ToPage[] = [];
  const disk = new HeldRest(name);
  const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: (m) => posted.push(m), workingSet: true, ...quick });
  await engine.start();
  await until(() => disk.rests === 1, 5_000, "the rest being read");
  // Dials go on failing while it is read, each of them said.
  const dials = hub.played.dials;
  await until(() => hub.played.dials > dials + 2, 5_000, "more dials");
  assert.deepEqual([statusOf(posted).whole, statusOf(posted).core], [false, true], "while it is read");
  disk.letOn();
  await until(() => statusOf(posted).whole, 5_000, "the rest read");
  const said = posted.flatMap((m) => (m.op === "status" ? [m.status.core] : []));
  assert.ok(said.includes(true) && said.slice(said.indexOf(true)).every((core) => core), `core once in is in: ${said}`);
  engine.stop();
  await engine.saveNow();
});

test("a grown copy cut while `open` comes, stopped before its rest is read: the device keeps the rows, and they are read at the next start", async () => {
  const name = "ws-grown-open-cut-unread";
  const jobs = await keptGrown(name);
  const all = inParts(600, [threadRow(1)], [askRow(1, 600)], []);
  const hub = playedHub(() => [welcomeJobs(600), ...all.slice(0, 5)]);
  const disk = new CountsRest(name);
  const a = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: () => {}, workingSet: true, ...quick });
  await a.start();
  await until(() => a.copy.kind("ask").size === 1, 5_000, "the asks");
  // Saved as far as it got, the line still up, and the page gone with no word.
  await a.saveNow();
  assert.equal(disk.rests, 0);
  assert.deepEqual((await kept(name, ...OPEN_KINDS)).counts, [1, jobs, 2, 0]);
  a.stop();
  await a.saveNow();
  const b = new Engine({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk(name), socket: NO_HUB, post: () => {}, workingSet: true, ...quick, offline: true });
  await b.start();
  assert.deepEqual(sizes(b), [1, jobs, 2, 0]);
  b.stop();
  await b.saveNow();
});

test("a bloated copy whose line is cut after `open` began to come leaves none of its old jobs for a later start to read", async () => {
  const name = "ws-bloated-open-cut";
  await keptBefore(name, 1_600, 3_000);
  // A hub that does not bound jobs: the copy is not let go, its collections are taken whole in place.
  const hub = playedHub(() => [welcome(600, true), ...inParts(600, [threadRow(1)], [askRow(1, 600)], []).slice(0, 5), CUT], undefined, (n) => (n === 0 ? "opens" : "fails"));
  const disk = new CountsRest(name);
  const posted: ToPage[] = [];
  const a = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: (m) => posted.push(m), workingSet: true, ...quick });
  await a.start();
  await until(() => hub.played.dials > 3, 5_000, "the line cut");
  assert.deepEqual([sizes(a), statusOf(posted).whole, statusOf(posted).caughtUp], [[1, 0, 0, 0], true, false], "short of its old rows, and `whole` (`Status.whole`)");
  a.stop();
  await a.saveNow();
  assert.equal(disk.rests, 0);
  assert.deepEqual((await kept(name, ...OPEN_KINDS)).counts, [1, 0, 0, 0]);
});

// ------------------------------------------ when a grown copy's rest is read

test("one dial that fails, or one line that goes and is back, reads no grown copy it would throw away", async () => {
  const all = inParts(600, [threadRow(1)], [], [put("job", jobRow(0, 1, 600))]);
  const cases: Array<[string, (n: number) => "opens" | "fails", (n: number) => object[]]> = [
    ["dial", (n) => (n === 0 ? "fails" : "opens"), () => all],
    ["cut", () => "opens", (n) => (n === 0 ? [...all.slice(0, 5), CUT] : all)],
    ["cut-dial", (n) => (n === 1 ? "fails" : "opens"), (n) => (n === 0 ? [...all.slice(0, 5), CUT] : all)],
  ];
  for (const [what, dial, script] of cases) {
    const name = `ws-grown-transient-${what}`;
    await keptGrown(name);
    const hub = playedHub((n) => [welcomeJobs(600), ...script(n)], undefined, dial);
    const disk = new CountsRest(name);
    const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: () => {}, workingSet: true, ...quick });
    await engine.start();
    await caughtUp(engine);
    assert.ok(hub.played.dials > 1, `${what}: dialled again`);
    assert.equal(disk.rests, 0, `${what}: never read`);
    assert.deepEqual(sizes(engine), [0, 1, 0, 0], `${what}: the hub's rows alone`);
    engine.stop();
    await engine.saveNow();
    assert.equal(disk.rests, 0);
  }
});

test("a grown copy's rest waits no longer than a moment: a dial that hangs, or a line that comes and goes, has it read", async () => {
  const cutShort = [welcomeJobs(600), ...inParts(600, [threadRow(1)], [], []).slice(0, 5), CUT];
  const cases: Array<[string, (n: number) => "opens" | "fails" | "hangs"]> = [
    ["hangs", (n) => (n === 0 ? "fails" : "hangs")],
    ["flaps", () => "opens"],
  ];
  for (const [what, dial] of cases) {
    const name = `ws-grown-grace-${what}`;
    const jobs = await keptGrown(name);
    const hub = playedHub(() => cutShort, undefined, dial);
    const disk = new CountsRest(name);
    const engine = new Engine({ url: "wss://hub.example.com/", token: "t", disk, socket: hub.socket, post: () => {}, workingSet: true, ...quick, dialMost: 60_000, owedGrace: 150 });
    await engine.start();
    await until(() => hub.played.dials > 1, 5_000, "the second dial");
    assert.equal(disk.rests, 0, `${what}: not at once`);
    await until(() => disk.rests === 1 && engine.whole, 5_000, `${what}: read`);
    await until(() => engine.copy.kind("job").size === jobs, 5_000, "the jobs");
    engine.stop();
    await engine.saveNow();
    assert.equal(disk.rests, 1);
  }
});
