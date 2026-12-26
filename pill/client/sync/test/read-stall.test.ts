// The device's reads (`loadFirst`, `loadRest`, `loadRuns`) given up or going on: one that keeps getting somewhere is
// waited for past its bound, up to a most; one given up ends its transaction, is never tried again, and holds up no
// save after it. A second read given up with no network leaves the first screen drawn and the device's copy as it was;
// the hub, once it answers, sends everything whole. A page frozen while a read is out, or its database opens, gives it
// one more bound, once. What the worker's own load took of the page's wait comes off the launch's read, to a least.

import "fake-indexeddb/auto";
import { after, before, test } from "node:test";
import type { TestContext } from "node:test";
import assert from "node:assert/strict";
import { deflateRawSync } from "node:zlib";

import { Pill, START_TIMEOUT_MS } from "../src/client.js";
import type { Port } from "../src/client.js";
import { SEP } from "../src/copy.js";
import { DiskTimeout, FREEZE_OVERSHOOT_MS, IdbDisk, LOAD_FIRST_MIN_MS, LOAD_FIRST_MOST_MS, LOAD_FIRST_TIMEOUT_MS, LOAD_MOST_STALLS, LOAD_REST_TIMEOUT_MS, OPEN_TIMEOUT_MS } from "../src/disk.js";
import type { Delta } from "../src/disk.js";
import { Engine } from "../src/engine.js";
import type { Row } from "../src/frames.js";
import type { Status, ToPage } from "../src/protocol.js";
import { until } from "./hub.js";

const tick = (ms = 0) => new Promise((r) => setTimeout(r, ms));

const unheard: unknown[] = [];
const hear = (e: unknown) => unheard.push(e);
before(() => process.on("unhandledRejection", hear));
after(() => {
  process.off("unhandledRejection", hear);
  assert.deepEqual(unheard, [], "no rejection nobody heard");
});

async function failsIn(p: Promise<unknown>): Promise<{ ms: number; error: Error }> {
  const t0 = performance.now();
  try {
    await p;
  } catch (error) {
    return { ms: performance.now() - t0, error: error as Error };
  }
  assert.fail("it did not fail");
}

// --- A database the test plays. ---

class Req {
  result: unknown = undefined;
  error: unknown = null;
  onsuccess: ((e: unknown) => void) | null = null;
  onerror: ((e: unknown) => void) | null = null;
  constructor(readonly op = "open") {}
  answer(result: unknown) {
    this.result = result;
    this.onsuccess?.({});
  }
}

class Tx {
  readonly reads: Req[] = [];
  aborted = 0;
  error: unknown = null;
  onerror: (() => void) | null = null;
  onabort: (() => void) | null = null;
  objectStore() {
    const read = (op: string) => () => {
      const r = new Req(op);
      this.reads.push(r);
      return r;
    };
    return { get: read("get"), getAll: read("getAll"), getAllKeys: read("getAllKeys"), openCursor: read("openCursor") };
  }
  /** As a browser: each read fails, then the transaction, in a later task. */
  abort() {
    this.aborted++;
    setTimeout(() => {
      for (const r of this.reads) {
        r.error = Object.assign(new Error("aborted"), { name: "AbortError" });
        r.onerror?.({});
      }
      this.onabort?.();
    }, 0);
  }
  /** Answers every read but the cursors (`openCursor`), as an empty database does. */
  answerPlain() {
    for (const r of this.reads) if (r.op !== "openCursor") r.answer(r.op === "get" ? undefined : []);
  }
  get cursors() {
    return this.reads.filter((r) => r.op === "openCursor");
  }
}

class Db {
  closed = 0;
  readonly txs: Tx[] = [];
  onclose: (() => void) | null = null;
  onversionchange: (() => void) | null = null;
  transaction() {
    const tx = new Tx();
    this.txs.push(tx);
    return tx;
  }
  close() {
    this.closed++;
  }
}

function heldFactory() {
  const opens: Req[] = [];
  const factory = {
    open() {
      const r = new Req();
      opens.push(r);
      return r;
    },
  } as unknown as IDBFactory;
  return { factory, opens };
}

const READS = [
  ["loadFirst", (disk: IdbDisk) => disk.loadFirst()],
  ["loadRest", (disk: IdbDisk) => disk.loadRest()],
  ["loadRuns", (disk: IdbDisk) => disk.loadRuns(["thr_1", "thr_2"])],
] as const;

const every = (ms: number, openTimeoutMs = 60_000) => ({ openTimeoutMs, loadFirstTimeoutMs: ms, loadRestTimeoutMs: ms, loadRunsTimeoutMs: ms });

for (const [name, read] of READS) {
  test(`${name} given up ends its transaction, lets its connection go, and is not tried again`, async () => {
    const { factory, opens } = heldFactory();
    const disk = new IdbDisk(`ends-${name}`, factory, every(80));
    const db = new Db();
    opens[0]!.answer(db);
    const { error } = await failsIn(read(disk));
    assert.ok(error instanceof DiskTimeout, String(error));
    assert.match(error.message, /got nowhere for 80 ms/);
    assert.deepEqual([db.txs.length, db.txs[0]!.aborted], [1, 1], "its one transaction ended");
    // The abort's own failures land now, on a connection let go: what `withDb` tries again for any read still wanted.
    await tick(20);
    assert.deepEqual([opens.length, db.txs.length, db.closed], [1, 1, 1], "nothing opened or read again");
    disk.close();
  });

  test(`${name} given up while its database opens begins nothing once it does`, async () => {
    const { factory, opens } = heldFactory();
    const disk = new IdbDisk(`late-${name}`, factory, every(50));
    const { error } = await failsIn(read(disk));
    assert.ok(error instanceof DiskTimeout, String(error));
    const db = new Db();
    opens[0]!.answer(db);
    await tick(10);
    assert.deepEqual([opens.length, db.txs.length, db.closed], [1, 0, 1], "closed as it lands, nothing read on it");
    disk.close();
  });

  test(`${name} given up while its database opens does not open again when that fails`, async () => {
    const { factory, opens } = heldFactory();
    const disk = new IdbDisk(`fails-late-${name}`, factory, every(50));
    const { error } = await failsIn(read(disk));
    assert.ok(error instanceof DiskTimeout, String(error));
    opens[0]!.onerror?.({});
    await tick(10);
    assert.equal(opens.length, 1);
    disk.close();
  });
}

/** `loadRest` on a database whose first cursor brings a record every `gap` ms, `records` of them, then (`ends`) its end. */
async function streaming(ms: number, gap: number, records: number, ends: boolean) {
  const { factory, opens } = heldFactory();
  const disk = new IdbDisk("streams", factory, every(ms));
  const db = new Db();
  opens[0]!.answer(db);
  const read = disk.loadRest();
  read.catch(() => {});
  await until(() => db.txs.length === 1);
  const tx = db.txs[0]!;
  tx.answerPlain();
  const [first, ...others] = tx.cursors;
  for (const r of others) r.answer(null);
  let n = 0;
  const next = () =>
    setTimeout(() => {
      if (tx.aborted) return;
      if (n === records) return ends ? first!.answer(null) : undefined;
      const id = `itm_${++n}`;
      first!.answer({ key: `item${SEP}${String(n).padStart(4, "0")}`, value: JSON.stringify([{ id, rev: n }]), continue: next });
    }, gap);
  next();
  return { disk, read, tx, opens };
}

test("a second read that keeps bringing records is waited for past its bound", async () => {
  const t0 = performance.now();
  const { disk, read } = await streaming(200, 40, 12, true);
  const { rows } = await read;
  assert.ok(performance.now() - t0 > 400, "longer in all than it may go without a record");
  assert.equal(rows.length, 12);
  disk.close();
});

test("a second read whose records stop is given up its bound after the last", async () => {
  const { disk, read, tx, opens } = await streaming(150, 40, 4, false);
  const { error, ms } = await failsIn(read);
  assert.ok(error instanceof DiskTimeout, String(error));
  assert.match(error.message, /got nowhere/);
  assert.ok(ms >= 280, `counted from the last record, not the start (${Math.round(ms)} ms)`);
  await tick(20);
  assert.deepEqual([tx.aborted, opens.length], [1, 1]);
  disk.close();
});

test("a second read whose records never end is given up at its most in all", async () => {
  const { disk, read, tx } = await streaming(100, 15, Infinity, false);
  const { error, ms } = await failsIn(read);
  assert.ok(error instanceof DiskTimeout, String(error));
  assert.match(error.message, new RegExp(`took longer than ${100 * LOAD_MOST_STALLS} ms`));
  assert.ok(ms >= 700 && ms < 2_000, `${Math.round(ms)} ms`);
  assert.equal(tx.aborted, 1);
  disk.close();
});

test("runs read one after another, and a database slow to open, count as getting somewhere", async () => {
  const { factory, opens } = heldFactory();
  const disk = new IdbDisk("steps", factory, every(200));
  const db = new Db();
  const first = disk.loadFirst();
  await tick(130);
  opens[0]!.answer(db);
  await tick(130);
  db.txs[0]!.answerPlain();
  for (const r of db.txs[0]!.cursors) r.answer(null);
  assert.equal(await first, null, "read, though opening and reading took longer than the bound together");
  const threads = ["thr_1", "thr_2", "thr_3", "thr_4"];
  const runs = disk.loadRuns(threads);
  await until(() => db.txs.length === 2);
  for (const [n, r] of db.txs[1]!.reads.entries()) {
    await tick(80);
    r.answer({ thread: threads[n] });
  }
  assert.equal((await runs).length, 4);
  disk.close();
});

test("the launch's read is given up, however steadily it gets on, before the page gives up on the worker", () => {
  assert.ok(LOAD_FIRST_TIMEOUT_MS < LOAD_FIRST_MOST_MS && LOAD_FIRST_MOST_MS < START_TIMEOUT_MS);
  assert.ok(LOAD_FIRST_MIN_MS > 0 && LOAD_FIRST_MIN_MS < START_TIMEOUT_MS - LOAD_FIRST_MOST_MS);
});

// --- The bounds as they ship, on a clock the test moves. ---

/** `setTimeout` and `performance.now()` for this test: time moves only as it says. */
function clockOf(t: TestContext) {
  let at = 0;
  t.mock.method(performance, "now", () => at);
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const heard = () => new Promise<void>((r) => setImmediate(r));
  const jump = async (ms: number) => {
    at += ms;
    t.mock.timers.tick(ms);
    await heard();
  };
  return {
    heard,
    /** Time goes by, each timer run within 100 ms of when it was set for. */
    async pass(ms: number) {
      for (let left = ms; left > 0; left -= 100) await jump(Math.min(100, left));
    },
    /** The page frozen for `ms`: on its return the timers run first, all late, before anything the database said. */
    freeze: jump,
  };
}

/** A read begun on a database already open, and how it stands. */
async function begun<T>(clock: ReturnType<typeof clockOf>, read: (disk: IdbDisk) => Promise<T>, opts: ConstructorParameters<typeof IdbDisk>[2] = {}) {
  const { factory, opens } = heldFactory();
  const disk = new IdbDisk("clocked", factory, opts);
  const db = new Db();
  opens[0]!.answer(db);
  const is: { got?: T; error?: Error } = {};
  read(disk).then(
    (got) => (is.got = got),
    (error: Error) => (is.error = error),
  );
  await clock.heard();
  const tx = db.txs[0]!;
  let n = 0;
  /** One more record of its first cursor. */
  const record = () => {
    const id = `itm_${++n}`;
    tx.cursors[0]!.answer({ key: `item${SEP}${String(n).padStart(4, "0")}`, value: JSON.stringify([{ id, rev: n }]), continue() {} });
  };
  /** Everything it asked for, answered. */
  const answer = async () => {
    tx.answerPlain();
    for (const r of tx.cursors) r.answer(null);
    await clock.heard();
  };
  const out = (why: string) => assert.deepEqual([is, tx.aborted], [{}, 0], why);
  const givenUp = (says: RegExp) => {
    assert.ok(is.error instanceof DiskTimeout, `given up: ${String(is.error)}`);
    assert.match(is.error.message, says);
    assert.deepEqual([tx.aborted, opens.length, db.closed], [1, 1, 1], "its transaction ended, its connection let go");
  };
  return { disk, is, record, answer, out, givenUp };
}

const loadFirst = (disk: IdbDisk) => disk.loadFirst();
const loadRest = (disk: IdbDisk) => disk.loadRest();

test("the launch's read, a record coming all along, goes on past its bound and is given up at 10 s", async (t) => {
  const clock = clockOf(t);
  const r = await begun(clock, loadFirst);
  for (let at = 0; at < LOAD_FIRST_MOST_MS - 500; at += 500) {
    await clock.pass(500);
    r.record();
  }
  await clock.pass(400);
  r.out(`still read at ${LOAD_FIRST_MOST_MS - 100} ms, past ${LOAD_FIRST_TIMEOUT_MS}`);
  await clock.pass(100);
  r.givenUp(/took longer than 10000 ms/);
});

test("the launch's read, with less left of the start than its bound, is given up when that is spent", async (t) => {
  const clock = clockOf(t);
  const r = await begun(clock, loadFirst, { loadFirstMostMs: 3_000 });
  await clock.pass(2_900);
  r.out("time is left");
  await clock.pass(100);
  r.givenUp(/took longer than 3000 ms/);
});

test("the launch's read, with nothing left of the start, fails at once and begins nothing; the connection serves what comes next", async () => {
  const { factory, opens } = heldFactory();
  const disk = new IdbDisk("spent", factory, { loadFirstMostMs: 0 });
  const db = new Db();
  await assert.rejects(disk.loadFirst(), DiskTimeout);
  opens[0]!.answer(db);
  await tick();
  assert.deepEqual([opens.length, db.txs.length, db.closed], [1, 0, 0], "nothing read, no second open");
  const rest = disk.loadRest();
  await until(() => db.txs.length === 1);
  db.txs[0]!.answerPlain();
  for (const r of db.txs[0]!.cursors) r.answer(null);
  assert.deepEqual((await rest).rows, []);
  assert.equal(opens.length, 1);
  disk.close();
});

// --- What is left of the page's wait once the worker has loaded. ---

/** Any time. */
const ORIGIN = 1_700_000_000_000;
const HOUR = 3_600_000;

/** The clocks of whichever context runs, the page or its worker: its age, its `timeOrigin`, and the wall clock. */
function clocksOf(t: TestContext) {
  const at = { age: 0, origin: ORIGIN, wall: ORIGIN };
  t.mock.method(performance, "now", () => at.age);
  t.mock.getter(performance, "timeOrigin", () => at.origin);
  t.mock.method(Date, "now", () => at.wall);
  return at;
}

/** What each launch's read is given at most, as its disk is told; the read itself is not made. */
function mostsOf(t: TestContext) {
  const mosts: unknown[] = [];
  t.mock.method(IdbDisk.prototype, "loadFirst", function (this: { loadFirstMostMs?: number }) {
    mosts.push(this.loadFirstMostMs);
    return Promise.resolve(null);
  });
  return mosts;
}

let workers = 0;
/** The tests whose `self` is put back at their end already. */
const mended = new WeakSet<TestContext>();

/** The worker's module loaded afresh, over a scope the test plays: what it posted, and the page's messages to it. */
async function freshWorker(t: TestContext) {
  // Once a test, before its first worker: a later one would take the worker before it for the real `self`, and `after`
  // hooks run in the order they were given, so the last to put one back would leave that.
  if (!mended.has(t)) {
    mended.add(t);
    const real = Object.getOwnPropertyDescriptor(globalThis, "self");
    t.after(() => (real ? Object.defineProperty(globalThis, "self", real) : delete (globalThis as { self?: unknown }).self));
  }
  const posted: ToPage[] = [];
  const listeners: Array<(e: MessageEvent) => void> = [];
  const self = { postMessage: (m: ToPage) => void posted.push(m), addEventListener: (type: string, fn: (e: MessageEvent) => void) => void (type === "message" && listeners.push(fn)) };
  Object.defineProperty(globalThis, "self", { value: self, configurable: true, writable: true });
  await import(`../src/worker.js?stall=${++workers}`);
  const send = (data: unknown) => {
    for (const fn of listeners) fn({ data } as MessageEvent);
  };
  return { posted, send };
}

const initOf = (name: string, more: object = {}) => ({ op: "init", url: "wss://hub.example.com/", token: "t", name, offline: true, ...more });

/** What the page posts as it starts a worker, first of all its messages. */
async function initPosted(port: Partial<Port> = {}) {
  const posted: Array<Record<string, unknown>> = [];
  const worker = { addEventListener() {}, ...port, postMessage: (m: Record<string, unknown>) => (posted.push(m), port.postMessage?.(m)) } as unknown as Port;
  await assert.rejects(Pill.start({ url: "wss://hub.example.com/", token: "t", worker, startTimeoutMs: 1 }), /not ready within 1 ms/);
  assert.equal(posted[0]!.op, "init");
  return posted[0]!;
}

test("a test that loads several workers leaves `self` as it found it, there or not", async (t) => {
  const found = Object.getOwnPropertyDescriptor(globalThis, "self");
  t.after(() => (found ? Object.defineProperty(globalThis, "self", found) : delete (globalThis as { self?: unknown }).self));
  const own: PropertyDescriptor = { value: { real: true }, configurable: true, writable: true, enumerable: false };
  for (const [what, before] of [["not there", undefined], ["there", own]] as const) {
    delete (globalThis as { self?: unknown }).self;
    if (before) Object.defineProperty(globalThis, "self", before);
    await t.test(what, async (t) => {
      for (let i = 0; i < 3; i++) await freshWorker(t);
      assert.notEqual((globalThis as { self?: unknown }).self, before?.value, "a worker's meanwhile");
    });
    const after = Object.getOwnPropertyDescriptor(globalThis, "self");
    assert.deepEqual(after, before, what);
    assert.equal(after?.value, before?.value, `${what}: the very one`);
  }
});

test("the page says when its wait for the worker began, by the wall clock", async (t) => {
  const at = clocksOf(t);
  // Its `timeOrigin` an hour from the wall clock, as after the clock was set since it loaded.
  Object.assign(at, { age: 5_000, origin: ORIGIN - HOUR, wall: ORIGIN + 5_000 });
  // Whatever the page does before its first message is part of the wait.
  const init = await initPosted({ addEventListener: () => void ((at.age += 40), (at.wall += 40)) });
  assert.equal(init.startedAt, ORIGIN + 5_000);
});

test("a page with no `performance` says it by its wall clock", async (t) => {
  t.mock.method(Date, "now", () => ORIGIN + 7);
  const real = Object.getOwnPropertyDescriptor(globalThis, "performance")!;
  const mend = () => Object.defineProperty(globalThis, "performance", real);
  t.after(mend);
  Object.defineProperty(globalThis, "performance", { value: undefined, configurable: true, writable: true });
  assert.equal((await initPosted({ postMessage: mend })).startedAt, ORIGIN + 7);
});

test("the worker takes what the page has waited already off the launch's read, and always leaves it a little", async (t) => {
  // No timers played: its databases open after this test, and would clear theirs from the next one's clock.
  const at = clocksOf(t);
  const mosts = mostsOf(t);
  for (const [what, ms, startedAt, most] of [
    // The page says when its wait began. Chromium: the worker is 20 ms old however long its main script took to fetch.
    ["a script that took 3 s", 20, ORIGIN + 20 - 3_000, LOAD_FIRST_MOST_MS - 3_000],
    ["a worker as old as the wait", 4_000, ORIGIN, LOAD_FIRST_MOST_MS - 4_000],
    ["a script that took 9.6 s", 20, ORIGIN + 20 - 9_600, LOAD_FIRST_MIN_MS],
    ["a script that took 11.5 s", 20, ORIGIN + 20 - 11_500, LOAD_FIRST_MIN_MS],
    // The wall clock set back meanwhile, a little or a lot: never less than the worker's age.
    ["less said than the worker's age", 4_000, ORIGIN + 1_000, LOAD_FIRST_MOST_MS - 4_000],
    ["a wait said to begin later than now", 4_000, ORIGIN + 60_000, LOAD_FIRST_MOST_MS - 4_000],
    ["the clock set back an hour, 11.5 s old", 11_500, ORIGIN + HOUR, LOAD_FIRST_MIN_MS],
    // It does not, or not so it can be read: the worker's age.
    ["not said, no age", 0, undefined, LOAD_FIRST_MOST_MS],
    ["not said", 4_000, undefined, LOAD_FIRST_MOST_MS - 4_000],
    ["not said, 11.5 s old", 11_500, undefined, LOAD_FIRST_MIN_MS],
    ["not a number", 4_000, NaN, LOAD_FIRST_MOST_MS - 4_000],
    ["not finite", 4_000, -Infinity, LOAD_FIRST_MOST_MS - 4_000],
    ["no number at all", 4_000, null, LOAD_FIRST_MOST_MS - 4_000],
  ] as const) {
    const w = await freshWorker(t);
    // Its `timeOrigin` an hour from the wall clock, as after the clock was set since it started: nothing counts from it.
    Object.assign(at, { age: ms, origin: ORIGIN - HOUR, wall: ORIGIN + ms });
    w.send(initOf(`spent-${workers}`, startedAt === undefined ? {} : { startedAt }));
    await tick();
    w.send({ op: "stop" });
    assert.deepEqual(mosts.splice(0), [most], what);
  }
});

test("the clock set between the page's load and the worker's takes nothing off the launch's read", async (t) => {
  const at = clocksOf(t);
  const mosts = mostsOf(t);
  for (const [what, set] of [["on an hour", HOUR], ["back an hour", -HOUR]] as const) {
    // The page loaded 60 s ago; the clock was set since, which its `timeOrigin` does not hear of.
    Object.assign(at, { age: 60_000, origin: ORIGIN - 60_000, wall: ORIGIN + set });
    const { startedAt } = await initPosted();
    // The worker, 164 ms later and 20 ms old, its `timeOrigin` by the clock as set.
    const w = await freshWorker(t);
    Object.assign(at, { age: 20, origin: ORIGIN + set + 144, wall: ORIGIN + set + 164 });
    w.send(initOf(`set-${workers}`, { startedAt }));
    await tick();
    w.send({ op: "stop" });
    assert.deepEqual(mosts.splice(0), [LOAD_FIRST_MOST_MS - 164], what);
  }
});

/** Longer than a read after the launch's may take in all. */
const AWAY = LOAD_REST_TIMEOUT_MS * LOAD_MOST_STALLS + 6_000;

for (const [name, read] of READS.slice(1)) {
  test(`${name} out while the page is frozen, longer than it may take in all: what the database said meanwhile is heard`, async (t) => {
    const clock = clockOf(t);
    const r = await begun<unknown>(clock, read);
    await clock.pass(1_000);
    await clock.freeze(AWAY);
    r.out("not given up as the page returns");
    await clock.pass(LOAD_REST_TIMEOUT_MS - 100);
    r.out("given its whole bound again");
    await r.answer();
    assert.ok(r.is.got !== undefined && r.is.error === undefined, `read: ${String(r.is.error)}`);
    r.disk.close();
  });
}

test("a second read that says nothing after a freeze is given up its bound later", async (t) => {
  const clock = clockOf(t);
  const r = await begun(clock, loadRest);
  await clock.freeze(AWAY);
  await clock.pass(LOAD_REST_TIMEOUT_MS - 100);
  r.out("its one more bound");
  await clock.pass(100);
  r.givenUp(/got nowhere for 8000 ms/);
});

test("a second read is given more time for a freeze once: at the next it is given up", async (t) => {
  const clock = clockOf(t);
  const r = await begun(clock, loadRest);
  await clock.freeze(20_000);
  r.record();
  r.out("the first");
  await clock.freeze(20_000);
  r.givenUp(/got nowhere for 8000 ms/);
});

test("a timer a little late is no freeze: the read is given up", async (t) => {
  const clock = clockOf(t);
  const r = await begun(clock, loadRest);
  await clock.freeze(LOAD_REST_TIMEOUT_MS + FREEZE_OVERSHOOT_MS - 100);
  r.givenUp(/got nowhere for 8000 ms/);
});

test("the launch's read out while the page is frozen: heard if time is left, never past its most", async (t) => {
  const clock = clockOf(t);
  const heard = await begun(clock, loadFirst);
  await clock.freeze(LOAD_FIRST_MOST_MS - 500);
  heard.out("not given up as the page returns");
  await heard.answer();
  assert.deepEqual(heard.is, { got: null }, "read: an empty database");
  heard.disk.close();

  const silent = await begun(clock, loadFirst);
  await clock.freeze(LOAD_FIRST_MOST_MS - 500);
  await clock.pass(400);
  silent.out("its most not reached");
  await clock.pass(100);
  silent.givenUp(/took longer than 10000 ms/);

  const long = await begun(clock, loadFirst);
  await clock.freeze(LOAD_FIRST_MOST_MS);
  long.givenUp(/took longer than 10000 ms|got nowhere for 8000 ms/);
});

// --- Frozen while the database opens. ---

/** A read begun while its database is still opening, and how it stands. */
async function opening<T>(clock: ReturnType<typeof clockOf>, read: (disk: IdbDisk) => Promise<T>, opts: ConstructorParameters<typeof IdbDisk>[2] = {}) {
  const { factory, opens } = heldFactory();
  const disk = new IdbDisk("opening", factory, opts);
  const db = new Db();
  const is: { got?: T; error?: Error } = {};
  read(disk).then(
    (got) => (is.got = got),
    (error: Error) => (is.error = error),
  );
  await clock.heard();
  /** The open lands. */
  const land = async () => {
    opens[0]!.answer(db);
    await clock.heard();
  };
  /** Everything the read asked for, answered as an empty database does. */
  const answer = async () => {
    db.txs[0]!.answerPlain();
    for (const r of db.txs[0]!.cursors) r.answer(null);
    await clock.heard();
  };
  const out = (why: string) => assert.deepEqual([is, opens.length], [{}, 1], why);
  /** Given up, and nothing left behind: no second open, and the first closed as it lands, nothing read on it. */
  const givenUp = async (says: RegExp) => {
    assert.ok(is.error instanceof DiskTimeout, `given up: ${String(is.error)}`);
    assert.match(is.error.message, says);
    await land();
    assert.deepEqual([opens.length, db.txs.length, db.closed], [1, 0, 1], "closed as it lands, nothing read on it");
    disk.close();
  };
  return { disk, db, is, land, answer, out, givenUp };
}

/** Bounded by the open alone. */
const loadOutbox = (disk: IdbDisk) => disk.loadOutbox();
const OPEN_SPENT = new RegExp(`opening the device's database took longer than ${OPEN_TIMEOUT_MS} ms`);

for (const [name, read] of READS) {
  test(`${name}, the page frozen for 6 s while the database opens: the open that lands on its return is read`, async (t) => {
    const clock = clockOf(t);
    const r = await opening<unknown>(clock, read);
    await clock.freeze(6_000);
    r.out("not given up as the page returns");
    await r.land();
    assert.equal(r.db.txs.length, 1, "read on that connection");
    await r.answer();
    assert.ok(r.is.got !== undefined && r.is.error === undefined, `read: ${String(r.is.error)}`);
    assert.equal(r.db.closed, 0);
    r.disk.close();
  });
}

test("an open that never lands is given up at 5 s, no freeze about it", async (t) => {
  const clock = clockOf(t);
  for (const read of [loadFirst, loadRest, loadOutbox]) {
    const r = await opening<unknown>(clock, read);
    await clock.pass(OPEN_TIMEOUT_MS - 100);
    r.out("time is left");
    await clock.pass(100);
    await r.givenUp(OPEN_SPENT);
  }
});

test("an open's timer a little late is no freeze: the open is given up", async (t) => {
  const clock = clockOf(t);
  const r = await opening(clock, loadOutbox);
  await clock.freeze(OPEN_TIMEOUT_MS + FREEZE_OVERSHOOT_MS - 100);
  await r.givenUp(OPEN_SPENT);
});

test("an open that says nothing after a freeze is given up its time later", async (t) => {
  const clock = clockOf(t);
  // `loadRest` after a freeze past its own bound, which is given again too: the open's ends first.
  for (const [read, frozen] of [[loadOutbox, 6_000], [loadRest, LOAD_REST_TIMEOUT_MS + FREEZE_OVERSHOOT_MS]] as const) {
    const r = await opening<unknown>(clock, read);
    await clock.freeze(frozen);
    await clock.pass(OPEN_TIMEOUT_MS - 100);
    r.out("its one more time");
    await clock.pass(100);
    await r.givenUp(OPEN_SPENT);
  }
});

test("an open is given more time for a freeze once: at the next it is given up", async (t) => {
  const clock = clockOf(t);
  const r = await opening(clock, loadOutbox);
  await clock.freeze(6_000);
  r.out("the first");
  await clock.freeze(6_000);
  await r.givenUp(OPEN_SPENT);
});

test("the launch's read, the page frozen while the database opens, never goes past its most", async (t) => {
  const clock = clockOf(t);
  const short = await opening(clock, loadFirst, { loadFirstMostMs: 7_000 });
  await clock.freeze(6_000);
  await clock.pass(900);
  short.out("time is left");
  await clock.pass(100);
  await short.givenUp(/took longer than 7000 ms/);

  const whole = await opening(clock, loadFirst);
  await clock.freeze(LOAD_FIRST_MOST_MS - 500);
  await clock.pass(400);
  whole.out("time is left");
  await clock.pass(100);
  await whole.givenUp(/took longer than 10000 ms/);

  const spent = await opening(clock, loadFirst);
  await clock.freeze(LOAD_FIRST_MOST_MS);
  await spent.givenUp(/took longer than 10000 ms|got nowhere for 8000 ms/);
});

// --- The browser's own database, its second read wedged. ---

const THREAD = "thr_03100000000000000000000000";
const OTHER = "thr_03200000000000000000000000";
const ACCOUNTS: Row[] = ["Anthropic", "OpenAI"].map((name) => ({ name, rev: 5 }));
const ITEM: Row = { id: "itm_1", rev: 5 };

const kept = (): Delta => ({
  wholes: [["thread", [{ id: THREAD, rev: 1 }]], ["account", ACCOUNTS], ["item", [ITEM]]],
  emptied: [],
  rows: new Map(),
  have: { core: 5, open: 5, threads: 5 },
  member: "mem_1",
  runs: [],
  runsGone: [],
});

async function keep(name: string) {
  const disk = new IdbDisk(name, indexedDB);
  await disk.save(kept());
  disk.close();
}

/** What a healthy launch reads of the database, and closes it. */
async function onDevice(name: string) {
  const disk = new IdbDisk(name, indexedDB);
  const first = (await disk.loadFirst())!;
  const rest = await disk.loadRest();
  disk.close();
  const keys = (rows: Array<[string, string, Row]>, kind: string) => rows.filter(([k]) => k === kind).map(([, key]) => key).sort();
  return { have: first.have, threads: keys(first.rows, "thread"), accounts: keys(rest.rows, "account"), items: keys(rest.rows, "item") };
}

test("a worker 11.5 s in loading still draws the device's copy with no network", async (t) => {
  await keep("slow-load");
  const real = performance.now.bind(performance);
  const from = real();
  t.mock.method(performance, "now", () => 20 + real() - from);
  const w = await freshWorker(t);
  w.send(initOf("slow-load", { startedAt: Date.now() - 11_500 }));
  await until(() => w.posted.some((m) => m.op === "status" && m.status.ready), 3_000, "ready");
  w.send({ op: "sub", sub: 1, what: { list: { kind: "thread" } } });
  const drawn = () => w.posted.flatMap((m) => (m.op === "values" ? m.values : [])).find((v) => v.sub === 1)?.value;
  await until(() => drawn() !== undefined, 3_000, "the list");
  assert.deepEqual(drawn(), [THREAD]);
  w.send({ op: "stop" });
});

/**
 * Wedges every second read: its transaction stays open (it reads on and on) and tells its reader nothing, so a save
 * waits behind it until it is aborted. Undone by what it returns.
 */
function wedgeRest() {
  const real = IDBDatabase.prototype.transaction;
  IDBDatabase.prototype.transaction = function (this: IDBDatabase, stores, mode, ...more) {
    const tx = real.call(this, stores, mode, ...more);
    if (mode !== "readonly" || !Array.isArray(stores) || stores.join() !== "base,rows,meta") return tx;
    const on = () => {
      tx.objectStore("meta").get("have").onsuccess = on;
    };
    on();
    const read = () => ({});
    return { objectStore: () => ({ get: read, getAll: read, getAllKeys: read, openCursor: read }), abort: () => tx.abort() } as unknown as IDBTransaction;
  };
  return () => {
    IDBDatabase.prototype.transaction = real;
  };
}

test("a save after a second read given up does not wait behind it", async () => {
  await keep("save-after");
  const mend = wedgeRest();
  const disk = new IdbDisk("save-after", indexedDB, { loadRestTimeoutMs: 60 });
  try {
    const { error } = await failsIn(disk.loadRest());
    assert.ok(error instanceof DiskTimeout, String(error));
    const saved = disk.save({ ...kept(), wholes: [["thread", [{ id: OTHER, rev: 6 }]]], have: { core: 6, open: 6, threads: 6 } }).then(() => "saved");
    assert.equal(await Promise.race([saved, tick(2_000).then(() => "still waiting")]), "saved");
  } finally {
    mend();
    disk.close();
  }
  const now = await onDevice("save-after");
  assert.deepEqual([now.threads, now.have.core], [[OTHER], 6]);
});

/** A WebSocket the engine dials, the test playing the hub; none opens while `up` is false. */
class HubSocket {
  static made: HubSocket[] = [];
  static up = false;
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;
  readyState = 0;
  binaryType = "blob";
  bufferedAmount = 0;
  hello = false;
  onopen: ((e: unknown) => void) | null = null;
  onmessage: ((e: unknown) => void) | null = null;
  onclose: ((e: unknown) => void) | null = null;
  onerror: ((e: unknown) => void) | null = null;
  constructor(readonly url: string) {
    HubSocket.made.push(this);
    setTimeout(() => {
      if (this.readyState !== 0) return;
      if (!HubSocket.up) return this.close(1006, "no network");
      this.readyState = 1;
      this.onopen?.({ type: "open" });
    }, 0);
  }
  send() {
    this.hello = true;
  }
  close(code = 1000, reason = "") {
    if (this.readyState >= 2) return;
    this.readyState = 3;
    setTimeout(() => this.onclose?.({ type: "close", code, reason }), 0);
  }
  say(...frames: object[]) {
    for (const frame of frames) {
      const body = deflateRawSync(Buffer.from(JSON.stringify(frame)));
      const out = new Uint8Array(body.length + 2);
      out[0] = out[1] = 1;
      out.set(body, 2);
      this.onmessage?.({ data: out.buffer });
    }
  }
}

const put = (kind: string, row: Row) => ({ change: "put", row: { kind, row } });
const welcome = (rev: number) => ({ t: "welcome", member: "mem_1", rev, version: 1, features: ["catch_up_parts"], hub_key: "hpk_0123456789abcdef0123", device: "dev_1" });

const THREADS = 1;
const ACCOUNT_LIST = 2;

function launch(name: string, up: boolean, loadRestTimeoutMs = 60) {
  HubSocket.made = [];
  HubSocket.up = up;
  const lists = new Map<number, unknown>();
  const drawn: unknown[] = [];
  let last!: Status;
  let watching = false;
  /** What the page watches: asked for once the engine says it is ready, as `Pill.start` hands it over only then. */
  const watch = () =>
    engine.handle({
      op: "subs",
      subs: [
        { sub: THREADS, what: { list: { kind: "thread" } } },
        { sub: ACCOUNT_LIST, what: { list: { kind: "account" } } },
      ],
      unsubs: [],
    });
  const disk = new IdbDisk(name, indexedDB, { loadRestTimeoutMs });
  const engine = new Engine({
    url: "wss://hub.example.com/",
    token: "t",
    disk,
    post: (m: ToPage) => {
      if (m.op === "status") {
        last = m.status;
        if (last.ready && !watching) {
          watching = true;
          setTimeout(watch, 0);
        }
      }
      if (m.op !== "values") return;
      for (const v of m.values) {
        lists.set(v.sub, v.value);
        if (v.sub === THREADS) drawn.push(v.value);
      }
    },
    socket: HubSocket as unknown as typeof WebSocket,
    locks: null,
    waitFirst: 1,
    waitMost: 5,
    saveEvery: 600_000,
    checkpointAfter: 600_000,
  });
  void engine.start();
  /** A line of the engine's that said hello, open now. */
  const line = async () => {
    const open = () => HubSocket.made.find((ws) => ws.readyState === 1 && ws.hello);
    await until(() => open() !== undefined, 3_000, "a line's hello");
    return open()!;
  };
  /** Put away, then stopped, its last save in. */
  const end = async () => {
    engine.handle({ op: "shown", visible: false });
    engine.handle({ op: "stop" });
    await engine.saveNow();
  };
  return { engine, disk, lists, drawn, line, end, last: () => last };
}

/** `run` with a launch over a database whose second read never answers, stopped after it whatever came of it. */
async function wedged(name: string, up: boolean, run: (w: ReturnType<typeof launch>) => Promise<void>, loadRestTimeoutMs?: number) {
  const mend = wedgeRest();
  const w = launch(name, up, loadRestTimeoutMs);
  try {
    await run(w);
  } finally {
    await w.end();
    mend();
  }
}

test("no network and a second read given up: the first screen stays, and the device's copy is as it was at the next launch", async () => {
  await keep("offline");
  for (const launched of ["first", "second"]) {
    await wedged("offline", false, async (w) => {
      await until(() => w.engine.whole, 3_000, "the second read given up");
      await tick(20);
      assert.deepEqual(w.lists.get(THREADS), [THREAD], `the ${launched} launch draws the threads`);
      assert.ok(w.drawn.length > 0);
      for (const list of w.drawn) assert.deepEqual(list, [THREAD], "never an empty list");
      assert.equal(w.last().caughtUp, false);
      assert.deepEqual(w.engine.stats().have, { core: 0, open: 0, threads: 0 }, "the hub is asked for everything");
      await w.end();
      assert.equal(w.engine.stats().counts.saves, 0, "nothing to save");
    });
  }
  assert.deepEqual(await onDevice("offline"), { have: { core: 5, open: 5, threads: 5 }, threads: [THREAD], accounts: ["Anthropic", "OpenAI"], items: ["itm_1"] });
});

test("the hub answers after a second read given up with no network: everything is taken whole, and kept so", async () => {
  await keep("back");
  await wedged("back", false, async (w) => {
    await until(() => w.engine.whole, 3_000, "the second read given up");
    assert.deepEqual(w.lists.get(THREADS), [THREAD]);
    HubSocket.up = true;
    (await w.line()).say(
      welcome(9),
      { t: "rows", reset: ["core"], changes: [put("account", { name: "OpenRouter", rev: 9 })] },
      { t: "caught_up", rev: 9, part: "core" },
      { t: "rows", reset: ["threads"], changes: [put("thread", { id: OTHER, rev: 9 })] },
      { t: "rows", reset: ["open"], changes: [put("item", { id: "itm_2", rev: 9 })] },
      { t: "caught_up", rev: 9, part: "first" },
      { t: "caught_up", rev: 9, part: "threads" },
      { t: "caught_up", rev: 9 },
    );
    assert.equal(w.last().caughtUp, true);
    assert.deepEqual([w.lists.get(THREADS), w.lists.get(ACCOUNT_LIST)], [[OTHER], ["OpenRouter"]], "the hub's rows alone");
  });
  assert.deepEqual(await onDevice("back"), { have: { core: 9, open: 9, threads: 9 }, threads: [OTHER], accounts: ["OpenRouter"], items: ["itm_2"] });
});

test("a catch-up under way when the second read is given up, then no network: what came is kept over the device's rows, none of them lost", async () => {
  await keep("under-way");
  await wedged("under-way", true, async (w) => {
    // More items than a kind's changes are folded into its base past: one not read is not folded.
    const items = Array.from({ length: 300 }, (_, n) => put("item", { id: `itm_new_${n}`, rev: 6 }));
    (await w.line()).say(welcome(6), { t: "rows", changes: [put("thread", { id: OTHER, rev: 6 }), ...items] });
    assert.equal(w.engine.whole, false, "the read still out");
    HubSocket.up = false;
    await until(() => w.engine.whole, 3_000, "the second read given up");
    await tick(20);
    assert.deepEqual([...(w.lists.get(THREADS) as string[])].sort(), [THREAD, OTHER]);
  }, 400);
  const now = await onDevice("under-way");
  assert.deepEqual([now.threads, now.accounts, now.items.length], [[THREAD, OTHER], ["Anthropic", "OpenAI"], 301]);
  assert.ok(Math.max(now.have.core, now.have.open, now.have.threads) <= 5, "no revision past what is whole");
});

test("a collection the hub sent whole before the second read is given up is the hub's on the device too, though its first save fails; one not sent keeps the device's rows", async (t) => {
  await keep("half-sent");
  await wedged("half-sent", true, async (w) => {
    (await w.line()).say(welcome(9), { t: "rows", reset: ["core"], changes: [put("account", { name: "OpenRouter", rev: 9 })] }, { t: "rows", changes: [put("item", { id: "itm_2", rev: 9 })] });
    assert.equal(w.engine.whole, false, "the read still out");
    HubSocket.up = false;
    // The save after one that fails writes whole every kind but those unread.
    const save = t.mock.method(w.disk, "save", () => Promise.reject(new Error("the disk is full")), { times: 1 });
    await until(() => w.engine.whole, 3_000, "the second read given up");
    await w.engine.saveNow();
    assert.equal(save.mock.callCount(), 1);
    await w.engine.saveNow();
  }, 400);
  assert.deepEqual(await onDevice("half-sent"), { have: { core: 0, open: 0, threads: 0 }, threads: [THREAD], accounts: ["OpenRouter"], items: ["itm_1"] });
});
