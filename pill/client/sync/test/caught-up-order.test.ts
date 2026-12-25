// What `Status.caughtUp` promises a page: every value it speaks for came before it, and everything the device held is
// read. A screen that finds a list empty then reads what it looked for as gone (a provider's page goes back to Models),
// so an empty list must never stand beside `caughtUp` while its rows are on their way: not at a catch-up's end, not
// while the device's second read is out, not when that read fails, and not when a collection is sent again from nothing.

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";
import { deflateRawSync } from "node:zlib";

import { Pill } from "../src/client.js";
import type { Port } from "../src/client.js";
import { IdbDisk, NoDisk } from "../src/disk.js";
import type { Disk, First, Rest } from "../src/disk.js";
import { Engine } from "../src/engine.js";
import type { Row } from "../src/frames.js";
import type { Status, ToPage, Window } from "../src/protocol.js";
import { until } from "./hub.js";

const KEY = "hpk_0123456789abcdef0123";
const THREAD = "thr_03100000000000000000000000";

/** A WebSocket the engine dials, the test playing the hub. */
class HubSocket {
  static made: HubSocket[] = [];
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
      out[0] = 1;
      out[1] = 1;
      out.set(body, 2);
      this.onmessage?.({ data: out.buffer });
    }
  }
}

const put = (kind: string, row: Row) => ({ change: "put", row: { kind, row } });
const welcome = (rev: number, features = ["catch_up_parts"]) => ({ t: "welcome", member: "mem_1", rev, version: 1, features, hub_key: KEY, device: "dev_1" });
const ACCOUNTS: Row[] = ["Anthropic", "OpenAI", "OpenRouter"].map((name) => ({ name, rev: 5 }));
const DEVICES: Row[] = ["dev_1", "dev_2"].map((id) => ({ id, member: "mem_1", rev: 5 }));
const core = (rev: number) => ({ t: "rows", reset: ["core"], changes: [...ACCOUNTS.map((r) => put("account", { ...r, rev })), ...DEVICES.map((r) => put("device", { ...r, rev }))] });
/** A catch-up of every collection from nothing, in parts or in one. */
const whole = (rev: number, parted: boolean) => [
  core(rev),
  ...(parted ? [{ t: "caught_up", rev, part: "core" }] : []),
  { t: "rows", reset: ["threads"], changes: [] },
  { t: "rows", reset: ["open"], changes: [put("item", { id: "itm_1", rev })] },
  ...(parted ? [{ t: "caught_up", rev, part: "first" }, { t: "caught_up", rev, part: "threads" }] : []),
  { t: "caught_up", rev },
];

const ACCOUNT_LIST = 1;
const DEVICE_LIST = 2;
const SUBS = [
  { sub: ACCOUNT_LIST, what: { list: { kind: "account" } } },
  { sub: DEVICE_LIST, what: { list: { kind: "device" } } },
];

/** An engine, and what a page made of its messages in order: each status, with the lists as they stood when it came. */
function watched(disk: Disk, extra: Record<string, unknown> = {}) {
  HubSocket.made = [];
  const held = new Map<number, unknown>();
  const seen: Array<{ op: "status" | "caught_up"; status: Status; accounts: number; devices: number; held: Map<number, unknown> }> = [];
  let last!: Status;
  const posted: ToPage[] = [];
  const engine = new Engine({
    url: "wss://hub.example.com/",
    token: "t",
    disk,
    post: (m) => {
      posted.push(m);
      if (m.op === "values") for (const v of m.values) held.set(v.sub, v.value);
      if (m.op !== "status" && m.op !== "caught_up") return;
      if (m.op === "status") last = m.status;
      const n = (sub: number) => (held.get(sub) as string[] | undefined)?.length ?? 0;
      seen.push({ op: m.op, status: last, accounts: n(ACCOUNT_LIST), devices: n(DEVICE_LIST), held: new Map(held) });
    },
    socket: HubSocket as unknown as typeof WebSocket,
    locks: null,
    waitFirst: 1,
    waitMost: 5,
    saveEvery: 600_000,
    checkpointAfter: 600_000,
    ...extra,
  });
  const line = async (n: number) => {
    await until(() => HubSocket.made.length >= n && HubSocket.made[n - 1]!.hello, 3_000, `the hello of line ${n}`);
    return HubSocket.made[n - 1]!;
  };
  /** No status said `caughtUp` over lists that lack what the hub holds; and one did say it. */
  const holds = () => {
    const said = seen.filter((s) => s.status.caughtUp);
    assert.ok(said.length > 0, "caught up, said");
    for (const s of said) assert.deepEqual([s.accounts, s.devices], [ACCOUNTS.length, DEVICES.length], "the lists beside caughtUp");
    for (const s of seen) if (s.status.first) assert.deepEqual([s.accounts, s.devices], [ACCOUNTS.length, DEVICES.length], "the lists beside first");
  };
  return { engine, posted, seen, line, holds, last: () => last };
}

/** A device that held a copy at 5: accounts and devices are in the second read, which waits for `release`. */
function warmDisk(fail = false, kept: Partial<First> = {}) {
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  const first: First = { member: "mem_1", have: { core: 5, open: 5, threads: 5 }, tails: {}, rows: [["thread", THREAD, { id: THREAD, rev: 1 }]], outbox: [], deltas: new Map(), slim: [], ...kept };
  const rest: Rest = { rows: [...ACCOUNTS.map((r): [string, string, Row] => ["account", r.name as string, r]), ...DEVICES.map((r): [string, string, Row] => ["device", r.id as string, r])] };
  const disk: Disk = Object.assign(new NoDisk(), {
    loadFirst: async () => first,
    loadRest: async () => {
      await gate;
      if (fail) throw new Error("the device gave its copy no more");
      return rest;
    },
  });
  return { disk, release };
}

for (const parted of [true, false]) {
  test(`a first catch-up ${parted ? "in parts" : "in one"}: its lists are sent before the status that says caught up`, async () => {
    const w = watched(new NoDisk());
    const started = w.engine.start();
    try {
      await until(() => w.engine.ready, 2_000, "ready");
      w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
      const s = await w.line(1);
      s.say(welcome(6, parted ? undefined : []), ...whole(6, parted));
      // At once, in the same turn as the frame: nothing is left to a later flush.
      assert.equal(w.last().caughtUp, true);
      w.holds();
    } finally {
      w.engine.stop();
      await started.catch(() => {});
    }
  });
}

test("rows a frame touched just before the catch-up ended, a thread's window and a command settled by it, are sent before the status too", async () => {
  const w = watched(new NoDisk());
  const started = w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: [...SUBS, { sub: 3, what: { thread: THREAD } }, { sub: 4, what: { row: { kind: "thread", key: THREAD } } }], unsubs: [] });
    const s = await w.line(1);
    s.say(welcome(6));
    w.engine.handle({ op: "cmd", id: "c1", name: "thread.rename", args: { thread: THREAD, title: "Renamed" } });
    s.say(core(6), { t: "rows", reset: ["threads"], changes: [put("thread", { id: THREAD, title: "Old", rev: 1 })] }, { t: "rows", reset: ["open"], changes: [] });
    s.say({ t: "done", id: "c1", rev: 6, output: { kind: "done" } });
    s.say({ t: "rows", changes: [put("thread", { id: THREAD, title: "Hub's own", rev: 6 })] });
    s.say({ t: "pieces", thread: THREAD, after: 0, pieces: [{ seq: 1, at: 1, block: 1, entry: { kind: "note", text: "hello" } }] });
    s.say({ t: "caught_up", rev: 6 });
    w.holds();
    const said = w.seen.find((x) => x.status.caughtUp)!;
    assert.equal((said.held.get(3) as Window).pieces.length, 1, "the thread's window");
    assert.equal((said.held.get(4) as Row).title, "Hub's own", "the row as the hub has it, no longer as the command drew it");
  } finally {
    w.engine.stop();
    await started.catch(() => {});
  }
});

for (const more of [false, true]) {
  test(`a warm start whose catch-up ${more ? "in parts " : ""}ends before the device's second read: not caught up until that read's rows are sent`, async () => {
    const { disk, release } = warmDisk();
    const w = watched(disk);
    const started = w.engine.start();
    try {
      await until(() => w.engine.ready, 2_000, "ready");
      w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
      const s = await w.line(1);
      s.say(welcome(6), { t: "rows", changes: [put("thread", { id: THREAD, title: "Newer", rev: 6 })] });
      if (more) s.say({ t: "caught_up", rev: 6, part: "core" }, { t: "caught_up", rev: 6, part: "first" }, { t: "caught_up", rev: 6, part: "threads" });
      s.say({ t: "caught_up", rev: 6 });
      await new Promise((r) => setTimeout(r, 10));
      assert.equal(w.engine.caughtUp, true, "the catch-up did not wait for the read");
      assert.equal(w.last().ready, true, "the first screen draws all the same");
      assert.deepEqual([w.last().caughtUp, w.last().first, w.last().whole, w.last().sync?.phase], [false, false, false, "history"]);
      assert.equal(w.seen.some((x) => x.status.caughtUp || x.op === "caught_up"), false);
      release();
      await started;
      assert.deepEqual([w.last().caughtUp, w.last().whole, w.last().sync?.phase], [true, true, "ready"]);
      w.holds();
    } finally {
      release();
      w.engine.stop();
      await started.catch(() => {});
    }
  });
}

test("a second read that fails after the catch-up ended: not caught up again until the hub has sent every row", async () => {
  const { disk, release } = warmDisk(true);
  const w = watched(disk);
  const started = w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    (await w.line(1)).say(welcome(6), { t: "caught_up", rev: 6 });
    release();
    await started;
    assert.equal(w.last().caughtUp, false, "the copy was let go");
    (await w.line(2)).say(welcome(6), ...whole(6, true));
    assert.equal(w.last().caughtUp, true);
    assert.equal(w.last().resent, undefined);
    w.holds();
  } finally {
    release();
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("a second read that fails after a catch-up's first parts, before its end: the first screen is not said whole over lists never read", async () => {
  const { disk, release } = warmDisk(true);
  const w = watched(disk);
  const started = w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    (await w.line(1)).say(welcome(6), ...["core", "first", "threads"].map((part) => ({ t: "caught_up", rev: 6, part })));
    release();
    await started;
    assert.deepEqual([w.last().whole, w.last().first, w.last().caughtUp], [true, false, false]);
    assert.equal(w.seen.some((s) => s.status.first), false, "never said");
    (await w.line(2)).say(welcome(6), ...whole(6, true));
    assert.deepEqual([w.last().first, w.last().caughtUp], [true, true]);
    w.holds();
  } finally {
    release();
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("a second read that fails after the copy was let go: the copy taken since stands, and no other line is dialled", async () => {
  // A working set, and a hub that holds none: let go at the welcome, and taken whole on the next line.
  const { disk, release } = warmDisk(true, { workingSet: true, partial: true, wsJobsBounded: true });
  const w = watched(disk, { workingSet: true });
  const started = w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    (await w.line(1)).say(welcome(6));
    (await w.line(2)).say(welcome(6), ...whole(6, true));
    assert.deepEqual([w.engine.caughtUp, w.engine.whole], [true, false], "caught up, the read still out");
    release();
    await started;
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(HubSocket.made.length, 2, "no third line");
    assert.deepEqual([w.last().caughtUp, w.last().resent, w.engine.stats().have], [true, undefined, { core: 6, open: 6, threads: 6 }]);
    w.holds();
  } finally {
    release();
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("a second read that fails after the device was signed out: it stays signed out, nothing is on its way again", async () => {
  const { disk, release } = warmDisk(true);
  const w = watched(disk);
  const started = w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    (await w.line(1)).say(welcome(6), { t: "caught_up", rev: 6 }, { t: "bye", why: "token", reason: "this device was signed out" });
    assert.equal(w.last().signedOut, "this device was signed out");
    release();
    await started;
    await new Promise((r) => setTimeout(r, 30));
    assert.equal(HubSocket.made.length, 1, "never dialled again");
    assert.deepEqual([w.last().signedOut, w.last().sync?.phase, w.last().resent], ["this device was signed out", "offline", undefined]);
  } finally {
    release();
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("a second read that fails keeps the lists of the kinds read first until the hub answers: a thread it holds no more is in none then", async () => {
  const { disk, release } = warmDisk(true);
  const w = watched(disk);
  const started = w.engine.start();
  const THREAD_LIST = 3;
  const threads = () => w.seen.at(-1)!.held.get(THREAD_LIST);
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: [...SUBS, { sub: THREAD_LIST, what: { list: { kind: "thread" } } }], unsubs: [] });
    (await w.line(1)).say(welcome(6), { t: "caught_up", rev: 6 });
    assert.deepEqual(threads(), [THREAD], "the device's own, from the first read");
    release();
    await started;
    assert.deepEqual([threads(), w.last().caughtUp], [[THREAD], false], "drawn until the hub sends the threads whole");
    // The hub names no row it no longer holds: the threads come whole, and that one is not among them.
    (await w.line(2)).say(welcome(6), ...whole(6, true));
    assert.equal(w.last().caughtUp, true);
    assert.deepEqual(threads(), [], "no key without its row beside caughtUp");
    w.holds();
  } finally {
    release();
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("a second read that never answers: given up in time, and the copy taken whole from the hub", async () => {
  const before = new IdbDisk("rest-wedged", indexedDB);
  await before.save({
    wholes: [["thread", [{ id: THREAD, rev: 1 }]], ["account", ACCOUNTS], ["device", DEVICES]],
    emptied: [],
    rows: new Map(),
    have: { core: 5, open: 5, threads: 5 },
    member: "mem_1",
    runs: [],
    runsGone: [],
  });
  before.close();
  // The second read's transaction alone never answers, as a database process wedged on iOS.
  const real = IDBDatabase.prototype.transaction;
  let wedged = 0;
  IDBDatabase.prototype.transaction = function (this: IDBDatabase, stores, ...more) {
    if (!Array.isArray(stores) || stores.join() !== "base,rows,meta") return real.call(this, stores, ...more);
    wedged++;
    const read = () => ({});
    return { objectStore: () => ({ get: read, getAll: read, getAllKeys: read, openCursor: read }) } as unknown as IDBTransaction;
  };
  const w = watched(new IdbDisk("rest-wedged", indexedDB, { loadRestTimeoutMs: 100 }));
  void w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    (await w.line(1)).say(welcome(6), { t: "caught_up", rev: 6 });
    assert.deepEqual([wedged, w.last().whole, w.last().caughtUp, w.last().sync?.phase], [1, false, false, "history"], "syncing while it is out");
    // Not `started`: a read never given up would hold the test, and its engine's timers the run, for good.
    await until(() => w.last().whole, 3_000, "the second read given up");
    assert.equal(w.last().caughtUp, false, "the copy let go");
    (await w.line(2)).say(welcome(6), ...whole(6, true));
    assert.deepEqual([w.last().caughtUp, w.last().sync?.phase], [true, "ready"]);
    w.holds();
  } finally {
    IDBDatabase.prototype.transaction = real;
    w.engine.stop();
  }
});

test("moved to another way while the device's second read is out: that quiet catch-up's end is not told until the read's rows are sent", async () => {
  const { disk, release } = warmDisk();
  const w = watched(disk);
  const started = w.engine.start();
  const told = () => w.seen.filter((s) => s.op === "caught_up").length;
  /** Another way to the hub, open: the line moved onto it, and what it missed (nothing) caught up. */
  const move = async (rev: number) => {
    const n = HubSocket.made.length + 1;
    const ws = new HubSocket("ws://192.168.1.20:7420/");
    await until(() => ws.readyState === 1, 2_000, "the other way open");
    assert.equal(w.engine.line.swap(ws as unknown as WebSocket), true);
    (await w.line(n)).say(welcome(rev), { t: "caught_up", rev });
  };
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    (await w.line(1)).say(welcome(6), { t: "caught_up", rev: 6 });
    assert.deepEqual([w.engine.caughtUp, w.engine.whole], [true, false]);
    await move(7);
    assert.deepEqual([w.engine.caughtUp, w.engine.whole], [true, false], "caught up again, the read still out");
    assert.deepEqual([told(), w.last().caughtUp], [0, false], "not told: its lists are not read");
    release();
    await started;
    assert.deepEqual([told(), w.last().caughtUp], [0, true], "told by the status that says so, once its rows are sent");
    w.holds();
    // Read whole: the next move's end is told by itself, its status being no news.
    await move(8);
    assert.equal(told(), 1);
    w.holds();
  } finally {
    release();
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("caught up, then a collection sent whole again (fallen behind, or after a drop), or the copy let go: said before its lists come short", async () => {
  const w = watched(new NoDisk(), { workingSet: true });
  const started = w.engine.start();
  try {
    await until(() => w.engine.ready, 2_000, "ready");
    w.engine.handle({ op: "subs", subs: SUBS, unsubs: [] });
    const one = await w.line(1);
    one.say(welcome(6, ["catch_up_parts", "working_set"]), ...whole(6, true));
    assert.equal(w.last().caughtUp, true);
    // Behind, and nothing sent whole: caught up all along, as ever.
    one.say({ t: "behind", from: 6 });
    assert.deepEqual([w.last().caughtUp, w.last().sync?.phase], [true, "history"]);
    one.say({ t: "caught_up", rev: 7 });
    // Behind, and the accounts sent again: a list asked for mid-way holds none of them yet.
    one.say({ t: "behind", from: 7 }, { t: "rows", reset: ["core"], changes: [] });
    assert.deepEqual([w.last().caughtUp, w.last().resent], [false, true]);
    w.engine.handle({ op: "subs", subs: [SUBS[0]!], unsubs: [ACCOUNT_LIST] });
    one.say(...whole(8, true));
    assert.deepEqual([w.last().caughtUp, w.last().resent], [true, undefined]);
    // The next line's hub holds no working set: the copy is let go, and taken whole on the line after.
    one.close();
    (await w.line(2)).say(welcome(9));
    assert.deepEqual([w.last().caughtUp, w.last().resent], [false, true]);
    (await w.line(3)).say(welcome(9), ...whole(9, true));
    assert.equal(w.last().caughtUp, true);
    w.holds();
  } finally {
    w.engine.stop();
    await started.catch(() => {});
  }
});

test("back from the background: a quick catch-up is kept from the page, a copy sent again from nothing is not", () => {
  const listeners: Array<(e: MessageEvent) => void> = [];
  const port = { postMessage() {}, addEventListener: (_: string, fn: (e: MessageEvent) => void) => void listeners.push(fn) } as unknown as Port;
  const pill = new Pill(port);
  const up: Status = { line: "open", ready: true, whole: true, caughtUp: true, first: true, writer: true, rev: 6, member: "mem_1", waiting: 0, updateAvailable: null, updating: null };
  const say = (status: Partial<Status>) => listeners.forEach((fn) => fn({ data: { op: "status", status: { ...up, ...status } } } as MessageEvent));
  say({});
  const told: Status[] = [];
  pill.onStatus((s) => told.push(s));
  pill.resumed();
  say({ caughtUp: false, first: false });
  assert.equal(told.length, 0, "finding its way back: not said");
  say({ caughtUp: false, first: false, resent: true });
  assert.deepEqual(told.map((s) => s.caughtUp), [false], "its lists are about to come short: said at once");
  say({});
  assert.equal(told.at(-1)!.caughtUp, true);
  pill.stop();
});
