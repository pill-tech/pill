// How many of a project's tasks are in no outcome (the sidebar's "Other N"), on a device whose working set does not
// hold them: the hub's count (`other_item_counts`) comes with a catch-up's first part and moves with the batches; a
// task closed, dropped or moved here is taken off at once, once, and put back when the hub refuses; the count is kept on
// the device; a hub that says none leaves it to the page. And a page of those tasks alone (`noOutcome`), asked only of
// a hub that reads it. A hub played in this process first, then the real feed (the stand-in).

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";

import { IdbDisk } from "../src/disk.js";
import { ITEMS_PAGE_NO_OUTCOME, OTHER_ITEM_COUNTS, WORKING_SET_FEATURE } from "../src/frames.js";
import type { ClientFrame, Row } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import type { Local } from "../src/local.js";
import type { Answer } from "../src/protocol.js";
import { StandIn, until } from "./hub.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000, saveEvery: 20, locks: null };
const MEMBER = "mem_01JD0000000000000000000003";
const A = "prj_01JD0000000000000000000001";
const B = "prj_01JD0000000000000000000002";
const OUT = "out_01JD0000000000000000000021";
const id = (n: number) => `itm_01JD00000000000000000001${String(n).padStart(2, "0")}`;

type Hello = Extract<ClientFrame, { t: "hello" }>;
type Get = Extract<ClientFrame, { t: "get" }>;
type Cmd = Extract<ClientFrame, { t: "cmd" }>;

/** A hub played in this process: what it hears, what it answers a hello with (`script`), and what it says by itself (`push`). */
function playedHub(script: (n: number, hello: Hello) => object[]) {
  const heard = { hellos: [] as Hello[], gets: [] as Get[], cmds: [] as Cmd[] };
  let now: { play(frames: object[]): void; close(): void } | null = null;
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
      setImmediate(() => {
        this.readyState = 1;
        this.onopen?.({ type: "open" });
      });
    }
    play(frames: object[]) {
      const start = this.queue.length === 0;
      this.queue.push(...frames);
      if (!start) return;
      const next = () => {
        const frame = this.queue[0];
        if (!frame || this.readyState !== 1) return;
        const body = new TextEncoder().encode(JSON.stringify(frame));
        const out = new Uint8Array(body.length + 2);
        out[0] = 1;
        out.set(body, 2);
        this.onmessage?.({ data: out.buffer });
        this.queue.shift();
        if (this.queue.length) setImmediate(next);
      };
      setImmediate(next);
    }
    send(data: Uint8Array) {
      if (data[1] !== 0) return;
      const frame = JSON.parse(new TextDecoder().decode(data.subarray(2))) as ClientFrame;
      if (frame.t === "hello") {
        heard.hellos.push(frame);
        now = this;
        this.play(script(this.n, frame));
      } else if (frame.t === "cmd") heard.cmds.push(frame);
      else if (frame.t === "get") {
        heard.gets.push(frame);
        if (frame.what === "items_page") this.play([{ t: "items_page", req: frame.req, rev: 900, rows: [{ kind: "item", row: item(40) }], total: 72, has_more: true, next_cursor: "[1]" }]);
      }
    }
    close() {
      if (this.readyState >= 2) return;
      this.readyState = 3;
      setImmediate(() => this.onclose?.({ type: "close", code: 1000, reason: "" }));
    }
  } as unknown as typeof WebSocket;
  return { socket, heard, push: (...frames: object[]) => now!.play(frames), cut: () => now!.close() };
}

const item = (n: number, more: Row = {}): Row => ({
  id: id(n),
  project: A,
  outcome: null,
  title: `Task ${n}`,
  rank: String(n).padStart(6, "0"),
  state: "open",
  holder: { kind: "none" },
  closes_on: { kind: "manual" },
  rev: 100 + n,
  created_rev: 100 + n,
  ...more,
});
const put = (kind: string, row: Row) => ({ change: "put", row: { kind, row } });
const gone = (n: number, rev: number) => ({ change: "gone", row: { kind: "item", id: id(n) }, rev });
const batch = (from: number, changes: object[], other_items?: Record<string, number>) => ({ t: "rows", from, to: from + 1, changes, ...(other_items ? { other_items } : {}) });

const welcome = (rev: number, features = [OTHER_ITEM_COUNTS, ITEMS_PAGE_NO_OUTCOME]) => ({
  t: "welcome", member: MEMBER, rev, batch_ms: 100, screenful: 400, warm_most: 64, version: 1,
  features: ["catch_up_parts", WORKING_SET_FEATURE, ...features], hub_key: "hpk_0123456789abcdef0123",
});
/** A whole catch-up in parts at `rev`: two projects and an outcome, these tasks held, and the counts with core. */
const whole = (rev: number, items: Row[], other_items?: Record<string, number>) => [
  { t: "rows", reset: ["core"], changes: [put("workspace", { name: "Played", rev: 1 }), put("project", { id: A, name: "A", state: "active", settings: {}, rev: 2, created_rev: 2 }), put("project", { id: B, name: "B", state: "active", settings: {}, rev: 3, created_rev: 3 }), put("outcome", { id: OUT, project: A, title: "Ship", state: "open", parent: null, rev: 4, created_rev: 4 })] },
  { t: "caught_up", rev, part: "core", ...(other_items ? { other_items } : {}) },
  { t: "rows", reset: ["threads"], changes: [], slim: true },
  { t: "caught_up", rev, part: "first" },
  { t: "caught_up", rev, part: "threads" },
  { t: "rows", reset: ["open"], changes: items.map((row) => put("item", row)) },
  { t: "caught_up", rev },
];

const start = (socket: typeof WebSocket, name: string, more: object = {}) =>
  startLocal({ url: "wss://hub.example.com/", token: "t", disk: new IdbDisk(name), socket, workingSet: true, ...quick, ...more });
/** Every count of A the page is told, in order. */
function told(local: Local): Array<number | null> {
  const seen: Array<number | null> = [];
  local.pill.watchOtherItemCounts((counts) => seen.push(counts ? (counts[A] ?? 0) : null));
  return seen;
}
const caughtUp = (local: Local) => local.pill.until((s) => s.caughtUp);
const settled = () => new Promise((r) => setTimeout(r, 60));

test("the hub's counts come with the first part, though the device holds none of the tasks, and move with the batches alone", async () => {
  // The catch-up stops after core: the count is there before any task could be.
  const hub = playedHub(() => [welcome(900), ...whole(900, [], { [A]: 2 }).slice(0, 2)]);
  const local = await start(hub.socket, "other-live");
  try {
    assert.equal(local.pill.otherItemCount(A), null, "nothing said yet");
    const seen = told(local);
    await until(() => local.pill.otherItemCount(A) !== null, 5_000, "the counts, with core");
    assert.deepEqual([local.pill.otherItemCount(A), local.pill.otherItemCount(B)], [2, 0], "a project left out has none");
    assert.equal(local.engine.caughtUp, false, "the premise: the catch-up goes on");
    assert.ok(hub.heard.hellos[0]!.features!.includes(OTHER_ITEM_COUNTS) && hub.heard.hellos[0]!.features!.includes(ITEMS_PAGE_NO_OUTCOME), "the hello says both");
    hub.push(...whole(900, [], {}).slice(2));
    await caughtUp(local);
    assert.equal(local.pill.otherItemCount(A), 2);

    hub.push(batch(900, [put("item", item(1, { rev: 901, created_rev: 901 }))], { [A]: 3 }), batch(901, [put("item", item(1, { title: "Renamed", rev: 902 }))]), batch(902, [], { [B]: 1 }));
    await until(() => local.pill.otherItemCount(B) === 1, 5_000, "the batches");
    hub.push(batch(903, [], { [A]: 1, [B]: 0 }), batch(904, [], { [A]: 0 }));
    await until(() => local.pill.otherItemCount(A) === 0, 5_000, "none left");
    assert.equal(local.pill.otherItemCount(B), 0);
    assert.deepEqual(seen.filter((n, i) => n !== seen[i - 1]), [2, 3, 1, 0]);
    assert.ok(seen.length <= 5, `told only as a count moves: ${seen}`);
    assert.equal(local.engine.counts.broken, 0);
  } finally {
    await local.close();
  }
});

test("a task closed, dropped or moved here is taken off at once and once, whichever of the answer and its batch comes first; a refused one is put back", async () => {
  const hub = playedHub(() => [welcome(900), ...whole(900, [item(1), item(2), item(3), item(4), item(5, { outcome: OUT })], { [A]: 9 })]);
  const local = await start(hub.socket, "other-ahead");
  try {
    await caughtUp(local);
    const seen = told(local);
    const { pill } = local;
    const sent = (n: number) => until(() => hub.heard.cmds.length === n, 5_000, `command ${n}`);

    // Closed: the answer first, then its batch.
    pill.send("item.close", { item: id(1), proof: { kind: "manual", note: "done" } });
    await until(() => pill.otherItemCount(A) === 8, 5_000, "closed here");
    await sent(1);
    hub.push({ t: "done", id: hub.heard.cmds[0]!.id, rev: 901, output: { kind: "done" } });
    await settled();
    assert.equal(pill.otherItemCount(A), 8, "answered, its batch on its way");
    hub.push(batch(900, [gone(1, 901)], { [A]: 8 }));
    await until(() => local.engine.copy.rev === 901, 5_000, "its batch");
    await settled();
    assert.equal(pill.otherItemCount(A), 8);

    // Dropped: the batch first, then the answer.
    pill.send("item.drop", { item: id(2), note: "not needed" });
    await until(() => pill.otherItemCount(A) === 7, 5_000, "dropped here");
    await sent(2);
    hub.push(batch(901, [gone(2, 902)], { [A]: 7 }));
    await until(() => local.engine.copy.rev === 902, 5_000, "its batch");
    await settled();
    assert.equal(pill.otherItemCount(A), 7, "the batch in, the answer on its way");
    hub.push({ t: "done", id: hub.heard.cmds[1]!.id, rev: 902, output: { kind: "done" } });
    await settled();
    assert.equal(pill.otherItemCount(A), 7);

    // Moved into an outcome.
    pill.send("item.move", { item: id(3), outcome: OUT });
    await until(() => pill.otherItemCount(A) === 6, 5_000, "moved here");
    await sent(3);
    hub.push(batch(902, [put("item", item(3, { outcome: OUT, rev: 903 }))], { [A]: 6 }), { t: "done", id: hub.heard.cmds[2]!.id, rev: 903, output: { kind: "done" } });
    await until(() => !pill.pending("item", id(3)) && local.engine.copy.rev === 903, 5_000, "moved there");
    await settled();
    assert.equal(pill.otherItemCount(A), 6);

    // One in an outcome closed: nothing of Other's.
    pill.send("item.close", { item: id(5), proof: { kind: "manual", note: "done" } });
    await sent(4);
    await settled();
    assert.equal(pill.otherItemCount(A), 6);

    // Refused: put back.
    pill.send("item.close", { item: id(4), proof: { kind: "manual", note: "done" } });
    await until(() => pill.otherItemCount(A) === 5, 5_000, "closed here");
    await sent(5);
    hub.push({ t: "refused", id: hub.heard.cmds[4]!.id, reason: "no", rejected: { why: "not_allowed", reason: "no" } });
    await until(() => pill.otherItemCount(A) === 6, 5_000, "put back");
    // Never a count on the way that is not one of these: nothing taken off twice.
    assert.deepEqual(seen, [8, 7, 6, 5, 6]);
  } finally {
    await local.close();
  }
});

test("a task closed with no line, and out of the hub's count by the time it is back, is taken off once all through the catch-up", async () => {
  let held: object[] = [];
  const hub = playedHub((n) => {
    if (n === 0) return [welcome(900), ...whole(900, [item(1), item(2)], { [A]: 5 })];
    // The close was heard with the hello: the counts are past it, and the device still holds the task's row until the
    // catch-up brings its going. Three were filed meanwhile.
    held = [{ t: "rows", changes: [gone(1, 950)] }, { t: "caught_up", rev: 950, part: "first" }, { t: "caught_up", rev: 950, part: "threads" }, { t: "caught_up", rev: 950 }];
    return [welcome(950), { t: "caught_up", rev: 950, part: "core", other_items: { [A]: 7 } }];
  });
  const local = await start(hub.socket, "other-returning", { waitFirst: 300, waitMost: 300 });
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    local.pill.send("item.close", { item: id(1), proof: { kind: "manual", note: "done" } });
    await until(() => local.pill.otherItemCount(A) === 4, 5_000, "closed here");
    await until(() => held.length > 0 && local.engine.copy.whole.has("core"), 5_000, "back, its core in");
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "never 6: the hub's count, with the task it is past taken off again");
    hub.push(...held);
    await until(() => local.pill.otherItemCount(A) === 7, 5_000, "the hub's");
    hub.push({ t: "done", id: hub.heard.cmds.at(-1)!.id, rev: 949, output: { kind: "done" } });
    await settled();
    assert.deepEqual(seen, [4, 7]);
  } finally {
    await local.close();
  }
});

test("the line cut again as that catch-up goes, the task still stands taken off once", async () => {
  const core = (rev: number, n: number) => [welcome(rev), { t: "caught_up", rev, part: "core", other_items: { [A]: n } }];
  const rest = (rev: number) => [{ t: "caught_up", rev, part: "first" }, { t: "caught_up", rev, part: "threads" }, { t: "caught_up", rev }];
  // The second line brings the task's going and is cut; the third brings the rest.
  const hub = playedHub((n) => (n === 0 ? [welcome(900), ...whole(900, [item(1), item(2)], { [A]: 5 })] : n === 1 ? [...core(950, 7), { t: "rows", changes: [gone(1, 950)] }] : core(960, 8)));
  const local = await start(hub.socket, "other-returning-twice", { waitFirst: 200, waitMost: 200 });
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    local.pill.send("item.close", { item: id(1), proof: { kind: "manual", note: "done" } });
    await until(() => hub.heard.hellos.length === 2 && local.engine.copy.get("item", id(1)) === undefined, 5_000, "its going");
    hub.cut();
    await until(() => hub.heard.hellos.length === 3 && local.engine.copy.whole.has("core"), 5_000, "back again");
    await settled();
    hub.push(...rest(960));
    await until(() => local.pill.otherItemCount(A) === 8, 5_000, "the hub's");
    await settled();
    assert.deepEqual(seen, [4, 8]);
  } finally {
    await local.close();
  }
});

type Leave = (local: Local) => { answer: Promise<Answer> };

/**
 * Task 1 of two held, moved off Other with no line (5 drawn as 4), then back: the hub's counts are in with core (`said`),
 * the command not yet answered, the catch-up going. `run` plays the rest; what the page is told from the cut on.
 */
async function returning(name: string, send: Leave, said: number, run: (hub: ReturnType<typeof playedHub>, local: Local, answer: Promise<Answer>) => Promise<void>) {
  const hub = playedHub((n) =>
    n === 0 ? [welcome(900), ...whole(900, [item(1), item(2)], { [A]: 5 })] : n === 1 ? [welcome(950), { t: "caught_up", rev: 950, part: "core", other_items: { [A]: said } }] : [],
  );
  const local = await start(hub.socket, name, { waitFirst: 200, waitMost: 200 });
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    const { answer } = send(local);
    await until(() => local.pill.otherItemCount(A) === 4, 5_000, "taken off here");
    await until(() => hub.heard.cmds.length === 1 && local.engine.copy.whole.has("core"), 5_000, "back, its core in, the command sent");
    await settled();
    assert.deepEqual([local.pill.otherItemCount(A), local.engine.caughtUp], [4, false], "the premise: the catch-up goes on");
    await run(hub, local, answer);
    return seen;
  } finally {
    await local.close();
  }
}
const REST = [{ t: "caught_up", rev: 950, part: "first" }, { t: "caught_up", rev: 950, part: "threads" }, { t: "caught_up", rev: 950 }];
const refuse = (hub: ReturnType<typeof playedHub>) => hub.push({ t: "refused", id: hub.heard.cmds.at(-1)!.id, reason: "no", rejected: { why: "not_allowed", reason: "no" } });
const LEAVES: Array<[string, Leave]> = [
  ["closed", ({ pill }) => pill.send("item.close", { item: id(1), proof: { kind: "manual", note: "done" } })],
  ["dropped", ({ pill }) => pill.send("item.drop", { item: id(1), note: "not needed" })],
  ["moved", ({ pill }) => pill.send("item.move", { item: id(1), outcome: OUT })],
];

for (const [how, send] of LEAVES) {
  test(`a task ${how} with no line and refused as the catch-up goes is counted again at once, as it is drawn again`, async () => {
    const seen = await returning(`other-refused-${how}`, send, 6, async (hub, local) => {
      refuse(hub);
      await until(() => local.pill.otherItemCount(A) === 5, 5_000, "put back");
      assert.equal(local.engine.read("item", id(1))?.outcome, null, "drawn again, in no outcome");
      assert.equal(local.engine.caughtUp, false, "before the catch-up ends");
      hub.push(...REST);
      await until(() => local.pill.otherItemCount(A) === 6, 5_000, "the hub's, at its end");
      await settled();
    });
    assert.deepEqual(seen, [4, 5, 6]);
  });

  test(`a task ${how} with no line and refused, the line cut before the catch-up ends: counted all the while there is none`, async () => {
    const seen = await returning(`other-refused-cut-${how}`, send, 6, async (hub, local, answer) => {
      // The refusal is the last thing heard.
      refuse(hub);
      assert.equal((await answer).ok, false);
      hub.cut();
      await local.pill.until((s) => s.line !== "open");
      await settled();
      assert.equal(local.pill.otherItemCount(A), 5);
      assert.ok(local.engine.read("item", id(1)));
      // Back on a line that says nothing yet: still so.
      await until(() => hub.heard.hellos.length === 3, 5_000, "dialled again");
      await settled();
      assert.equal(local.pill.otherItemCount(A), 5);
    });
    assert.deepEqual(seen, [4, 5]);
  });
}

test("a task moved with no line stays taken off once as the catch-up brings it moved, its command still waiting", async () => {
  const seen = await returning("other-moved-back", LEAVES[2]![1], 7, async (hub, local) => {
    hub.push({ t: "rows", changes: [put("item", item(1, { outcome: OUT, rev: 950 }))] });
    await until(() => local.engine.copy.get("item", id(1))?.outcome === OUT, 5_000, "its row");
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "drawn where the copy has it now, and out of the counts held still");
    hub.push(...REST);
    await until(() => local.pill.otherItemCount(A) === 7, 5_000, "the hub's");
    await settled();
  });
  assert.deepEqual(seen, [4, 7]);
});

test("a close refused because the task is gone already does not count it again", async () => {
  const seen = await returning("other-refused-gone", LEAVES[0]![1], 4, async (hub, local, answer) => {
    hub.push({ t: "rows", changes: [gone(1, 950)] });
    await until(() => local.engine.copy.get("item", id(1)) === undefined, 5_000, "its going");
    refuse(hub);
    assert.equal((await answer).ok, false);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "no task drawn again, none counted");
    hub.push(...REST);
    await caughtUp(local);
    await settled();
  });
  assert.deepEqual(seen, [4], "never 5 on the way");
});

/** Rows a catch-up brings: a task filed since the counts held (of revision 900) were said, or one changed since. */
const since = (n: number, more: Row = {}) => put("item", item(n, { rev: 940, created_rev: 940, ...more }));
const close = (local: Local, n: number) => local.pill.send("item.close", { item: id(n), proof: { kind: "manual", note: "done" } });
const park = (local: Local, n: number) => local.pill.send("item.park", { item: id(n), until: 4_102_444_800_000 });
/** The catch-up's rows in, and what the page is told of them. */
async function brought(hub: ReturnType<typeof playedHub>, local: Local, ...changes: object[]) {
  hub.push({ t: "rows", changes: [...changes, put("item", item(30, { outcome: OUT, rev: 940, created_rev: 940 }))] });
  await until(() => local.engine.copy.get("item", id(30)) !== undefined, 5_000, "its rows");
  await settled();
  assert.equal(local.engine.caughtUp, false, "the premise: the catch-up goes on");
}
/** A command here has moved how the task is drawn, and whatever count it moves told. */
async function drawn(local: Local, n: number, want: number, why: string) {
  await until(() => local.engine.read("item", id(n)) !== local.engine.copy.get("item", id(n)), 5_000, "drawn here");
  await settled();
  assert.equal(local.pill.otherItemCount(A), want, why);
}

test("a task filed since and closed here as the catch-up goes takes nothing off counts it was never in", async () => {
  // The hub's 5: task 1 closed, task 9 filed.
  const seen = await returning("other-filed-closed", LEAVES[0]![1], 5, async (hub, local) => {
    await brought(hub, local, gone(1, 930), since(9));
    close(local, 9);
    await drawn(local, 9, 4, "never 3");
    assert.equal(local.engine.read("item", id(9)), undefined);
    hub.push(...REST);
    await caughtUp(local);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "the hub's 5, the close taken off it");
  });
  assert.deepEqual(seen, [4], "4 all the way");
});

test("nor does one moved into an outcome; one still in no outcome as it is drawn is counted, once", async () => {
  const seen = await returning("other-filed-moved", LEAVES[0]![1], 6, async (hub, local) => {
    await brought(hub, local, gone(1, 930), since(9), since(10));
    local.pill.send("item.move", { item: id(9), outcome: OUT });
    await drawn(local, 9, 4, "in no count held, and in an outcome now");
    park(local, 10);
    await drawn(local, 10, 5, "put off for later, in no outcome: one more than the counts held say");
    hub.push(...REST);
    await caughtUp(local);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 5, "the hub's 6, the one moved taken off it");
  });
  assert.deepEqual(seen, [4, 5]);
});

test("a task filed since in an outcome counts for nothing here, moved out of it (drawn by the hub alone) or closed", async () => {
  const seen = await returning("other-filed-in-outcome", LEAVES[0]![1], 5, async (hub, local) => {
    await brought(hub, local, gone(1, 930), since(9, { outcome: OUT }), since(10, { outcome: OUT }));
    local.pill.send("item.move", { item: id(9), project: A, outcome: null });
    close(local, 10);
    await drawn(local, 10, 4, "neither was ever in Other here");
    hub.push(...REST);
    await until(() => local.pill.otherItemCount(A) === 5, 5_000, "the hub's");
    await settled();
  });
  assert.deepEqual(seen, [4, 5]);
});

test("a task the catch-up moves out of Other, or into it, is counted as the counts held have it once it is edited here", async () => {
  // Task 2 went to an outcome, task 5 came out of one, task 3 was closed.
  const hub = playedHub((n) => (n === 0 ? [welcome(900), ...whole(900, [item(1), item(2), item(3), item(5, { outcome: OUT })], { [A]: 8 })] : [welcome(950), { t: "caught_up", rev: 950, part: "core", other_items: { [A]: 6 } }]));
  const local = await start(hub.socket, "other-edited-after", { waitFirst: 200, waitMost: 200 });
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    close(local, 1);
    await until(() => hub.heard.cmds.length === 1 && local.engine.copy.whole.has("core"), 5_000, "back, its core in");
    await brought(hub, local, gone(1, 930), put("item", item(2, { outcome: OUT, rev: 931 })), gone(3, 932), put("item", item(5, { rev: 933 })));
    assert.equal(local.pill.otherItemCount(A), 7, "what the catch-up alone moved waits for its end");
    close(local, 5);
    await drawn(local, 5, 7, "in an outcome when the counts held were said: nothing to take off");
    close(local, 3);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 7, "gone already: nothing drawn");
    park(local, 2);
    await drawn(local, 2, 6, "it was in them, and is in an outcome now");
    hub.push(...REST);
    await caughtUp(local);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 5, "the hub's 6, the close of task 5 taken off it");
    assert.deepEqual(seen, [7, 6, 5], "never up, nor below the hub's on the way");
  } finally {
    await local.close();
  }
});

test("a task made before the counts held but not held here is in them: closed as the catch-up brings it, it is taken off", async () => {
  // Task 20 (made at 120, before 900) is past what the working set held; it changed since.
  const seen = await returning("other-not-held", LEAVES[0]![1], 4, async (hub, local) => {
    await brought(hub, local, gone(1, 930), put("item", item(20, { rev: 940 })));
    close(local, 20);
    await drawn(local, 20, 3, "one of the 5 held");
    hub.push(...REST);
    await caughtUp(local);
    await settled();
  });
  assert.deepEqual(seen, [4, 3], "and it stays so");
});

test("the line cut before the catch-up ends, what it brought is still in none of the counts held, through the next one too", async () => {
  const core = (rev: number, n: number) => [welcome(rev), { t: "caught_up", rev, part: "core", other_items: { [A]: n } }];
  const hub = playedHub((n) => (n === 0 ? [welcome(900), ...whole(900, [item(1), item(2)], { [A]: 5 })] : n === 1 ? core(950, 5) : core(960, 6)));
  const local = await start(hub.socket, "other-filed-cut", { waitFirst: 200, waitMost: 200 });
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    close(local, 1);
    await until(() => hub.heard.cmds.length === 1 && local.engine.copy.whole.has("core"), 5_000, "back, its core in");
    await brought(hub, local, gone(1, 930), since(9));
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    // Closed with no line: the copy holds it, the counts held never did.
    close(local, 9);
    await drawn(local, 9, 4, "never 3 with no line");
    await until(() => hub.heard.hellos.length === 3 && local.engine.copy.whole.has("core"), 5_000, "back again");
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "nor as the next one starts");
    // It sends task 9 again, and one filed before the first cut that the first one never came to.
    hub.push({ t: "rows", changes: [since(9), since(11), put("item", item(31, { outcome: OUT, rev: 955, created_rev: 955 }))] });
    await until(() => local.engine.copy.get("item", id(31)) !== undefined, 5_000, "its rows");
    close(local, 11);
    await drawn(local, 11, 4, "filed since the counts held, whichever catch-up brings it");
    hub.push({ t: "caught_up", rev: 960, part: "first" }, { t: "caught_up", rev: 960, part: "threads" }, { t: "caught_up", rev: 960 });
    await caughtUp(local);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "the hub's 6, both closes taken off it");
    assert.deepEqual(seen, [4], "4 all the way");
  } finally {
    await local.close();
  }
});

/**
 * Tasks 1, 2, 3, 5 (in an outcome) and 6 held at 900, five counted. Two lines cut: the first catch-up's counts (4, at 950)
 * stood at once, no command waiting, its tasks not come: task 2 went to an outcome, 3 was closed, 5 came out of one. Then
 * `offline` with no line, task 1 closed before it, and the next catch-up's core in (4 again, at 960).
 */
async function twiceCut(name: string, offline: (local: Local) => void, run: (hub: ReturnType<typeof playedHub>, local: Local) => Promise<void>) {
  const core = (rev: number) => [welcome(rev), { t: "caught_up", rev, part: "core", other_items: { [A]: 4 } }];
  const hub = playedHub((n) => (n === 0 ? [welcome(900), ...whole(900, [item(1), item(2), item(3), item(5, { outcome: OUT }), item(6)], { [A]: 5 })] : core(n === 1 ? 950 : 960)));
  const local = await start(hub.socket, name, { waitFirst: 200, waitMost: 200 });
  try {
    await caughtUp(local);
    hub.cut();
    await until(() => hub.heard.hellos.length === 2 && local.pill.otherItemCount(A) === 4, 5_000, "the premise: the counts stand at once");
    assert.equal(local.engine.copy.get("item", id(2))?.outcome, null, "the premise: the tasks are behind them");
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    close(local, 1);
    offline(local);
    await until(() => hub.heard.hellos.length === 3 && hub.heard.cmds.length > 0 && local.engine.copy.whole.has("core"), 5_000, "back again, its core in");
    await settled();
    await run(hub, local);
  } finally {
    await local.close();
  }
}
/** What the second of them brings of the tasks the counts of 950 were past already, and of one moved since. */
const LATE = [put("item", item(2, { outcome: OUT, rev: 931 })), gone(3, 932), put("item", item(5, { rev: 950 })), put("item", item(6, { outcome: OUT, rev: 955 }))];
/** The rest of it. */
const REST_960 = [{ t: "caught_up", rev: 960, part: "first" }, { t: "caught_up", rev: 960, part: "threads" }, { t: "caught_up", rev: 960 }];

test("two lines cut: a task the counts held were past already is counted as its row has it, not as the device held it", async () => {
  await twiceCut("other-two-cut", () => {}, async (hub, local) => {
    assert.equal(local.pill.otherItemCount(A), 3, "the 4, task 1 closed");
    await brought(hub, local, ...LATE);
    park(local, 2);
    await drawn(local, 2, 3, "in an outcome before the counts: nothing to take off");
    close(local, 5);
    await drawn(local, 5, 2, "in Other before them, at their very revision: taken off");
    park(local, 6);
    await drawn(local, 6, 1, "moved since: in them, and in an outcome now");
    hub.push(...REST_960);
    await caughtUp(local);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 2, "the hub's 4, tasks 1 and 5 closed here");
  });
});

test("and so is one moved here before its row came: what it was counted as is put right as the row comes", async () => {
  await twiceCut(
    "other-two-cut-moved",
    (local) => {
      for (const n of [2, 3, 5]) close(local, n);
    },
    async (hub, local) => {
      // By the rows held tasks 2 and 3 are in Other and 5 is not: no better is known yet.
      assert.equal(local.pill.otherItemCount(A), 1);
      const seen = told(local);
      await brought(hub, local, ...LATE);
      assert.equal(local.pill.otherItemCount(A), 2, "the 4, tasks 1 and 5 taken off it, 2 and 3 never in it");
      hub.push(...REST_960);
      await caughtUp(local);
      await settled();
      assert.deepEqual(seen, [2], "and it stays so");
    },
  );
});

test("two lines cut and every open task sent again: the row that comes wins over the one held as they were let go", async () => {
  await twiceCut("other-two-cut-whole", () => {}, async (hub, local) => {
    // Let go in one frame, sent in the next.
    hub.push({ t: "rows", reset: ["open"], changes: [] });
    await brought(hub, local, ...LATE);
    park(local, 2);
    await drawn(local, 2, 3, "in an outcome before the counts");
    close(local, 5);
    await drawn(local, 5, 2, "in Other before them");
    hub.push(...REST_960);
    await caughtUp(local);
  });
});

test("a catch-up that sends every open task again counts one held before it as it was", async () => {
  const hub = playedHub((n) => (n === 0 ? [welcome(900), ...whole(900, [item(1), item(2)], { [A]: 5 })] : [welcome(950), { t: "caught_up", rev: 950, part: "core", other_items: { [A]: 5 } }]));
  const local = await start(hub.socket, "other-sent-whole", { waitFirst: 200, waitMost: 200 });
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.cut();
    await local.pill.until((s) => s.line !== "open");
    close(local, 1);
    await until(() => hub.heard.cmds.length === 1 && local.engine.copy.whole.has("core"), 5_000, "back, its core in");
    hub.push({ t: "rows", reset: ["open"], changes: [put("item", item(2, { outcome: OUT, rev: 940 })), since(9), put("item", item(30, { outcome: OUT, rev: 940, created_rev: 940 }))] });
    await until(() => local.engine.copy.get("item", id(30)) !== undefined, 5_000, "its rows");
    park(local, 2);
    await drawn(local, 2, 3, "in the counts held, in an outcome now");
    close(local, 9);
    await drawn(local, 9, 3, "in none of them");
    hub.push(...REST);
    await caughtUp(local);
    await settled();
    assert.equal(local.pill.otherItemCount(A), 4, "the hub's 5, the close of task 9 taken off it");
    assert.deepEqual(seen, [4, 3, 4]);
  } finally {
    await local.close();
  }
});

test("a copy with no counts kept shows the hub's with the first part, a command waiting or not", async () => {
  const older = playedHub(() => [welcome(900, []), ...whole(900, [item(1)])]);
  const first = await start(older.socket, "other-upgraded");
  await caughtUp(first);
  first.pill.send("item.close", { item: id(1), proof: { kind: "manual", note: "done" } });
  await until(() => older.heard.cmds.length === 1, 5_000, "sent, never answered");
  await settled();
  await first.close();

  // The hub upgraded: its counts come with core, and nothing is held to stand till the catch-up ends.
  const hub = playedHub(() => [welcome(950), { t: "caught_up", rev: 950, part: "core", other_items: { [A]: 9 } }]);
  const local = await start(hub.socket, "other-upgraded");
  try {
    await until(() => local.pill.otherItemCount(A) === 8, 5_000, "the hub's, the close taken off");
    assert.equal(local.engine.caughtUp, false, "the catch-up still going");
  } finally {
    await local.close();
  }
});

test("counts that are none (a list, a string) are not taken, and a project is never read off the object's own", async () => {
  const hub = playedHub(() => [welcome(900), ...whole(900, [], { [A]: 2 })]);
  const local = await start(hub.socket, "other-malformed");
  try {
    await caughtUp(local);
    const seen = told(local);
    hub.push(batch(900, [], [5] as never), batch(901, [], "many" as never), { t: "behind", from: 902 }, { t: "caught_up", rev: 990, other_items: [7] });
    await until(() => local.engine.copy.rev === 990, 5_000, "all of it");
    await settled();
    assert.deepEqual([local.pill.otherItemCounts, seen], [{ [A]: 2 }, []], "as they were");
    assert.equal(local.pill.otherItemCount("constructor"), 0);
  } finally {
    await local.close();
  }
});

test("behind, the counts of the batches lost come with the catch-up that follows", async () => {
  const hub = playedHub(() => [welcome(900), ...whole(900, [], { [A]: 2, [B]: 4 })]);
  const local = await start(hub.socket, "other-behind");
  try {
    await caughtUp(local);
    hub.push({ t: "behind", from: 900 }, { t: "caught_up", rev: 990, other_items: { [A]: 11 } });
    await until(() => local.pill.otherItemCount(A) === 11, 5_000, "all of them again");
    assert.equal(local.pill.otherItemCount(B), 0, "in place of what was held, never beside it");
  } finally {
    await local.close();
  }
});

test("the counts are kept on the device: drawn with no network, with what is still waiting to be sent", async () => {
  const hub = playedHub(() => [welcome(900), ...whole(900, [item(1)], { [A]: 6 })]);
  const first = await start(hub.socket, "other-kept");
  await caughtUp(first);
  hub.push(batch(900, [], { [A]: 5 }));
  await until(() => first.pill.otherItemCount(A) === 5, 5_000, "a batch");
  first.pill.send("item.close", { item: id(1), proof: { kind: "manual", note: "done" } });
  await until(() => first.pill.otherItemCount(A) === 4, 5_000, "closed here, never answered");
  await first.close();
  assert.deepEqual((await new IdbDisk("other-kept").loadFirst())?.otherItemCounts, { [A]: 5 }, "as the hub said them");

  const again = await start(hub.socket, "other-kept", { offline: true });
  try {
    await until(() => again.pill.otherItemCount(A) === 4, 5_000, "the close, from the outbox");
    assert.equal(again.pill.otherItemCount(B), 0);
  } finally {
    await again.close();
  }
});

test("a hub that says no counts leaves them to the page, and those kept from before it go, on the device too", async () => {
  const newer = playedHub(() => [welcome(900), ...whole(900, [], { [A]: 6 })]);
  const first = await start(newer.socket, "other-older");
  await caughtUp(first);
  assert.equal(first.pill.otherItemCount(A), 6);
  assert.equal(first.pill.itemsPageNoOutcome, true);
  await first.close();

  const older = playedHub(() => [welcome(950, []), ...whole(950, [])]);
  const local = await start(older.socket, "other-older");
  try {
    await caughtUp(local);
    await until(() => local.pill.otherItemCount(A) === null, 5_000, "not known");
    assert.equal(local.pill.itemsPageNoOutcome, false);
    // It reads no `no_outcome` and would answer the whole project: never asked.
    await assert.rejects(local.pill.itemsPage({ project: A, noOutcome: true }), /does not page the items in no outcome/);
    assert.equal(older.heard.gets.filter((g) => g.what === "items_page").length, 0);
  } finally {
    await local.close();
  }
  assert.equal((await new IdbDisk("other-older").loadFirst())?.otherItemCounts, undefined);
});

test("signed out, the counts go with the copy", async () => {
  const hub = playedHub(() => [welcome(900), ...whole(900, [], { [A]: 6 })]);
  const local = await start(hub.socket, "other-signed-out");
  try {
    await caughtUp(local);
    assert.equal(local.pill.otherItemCount(A), 6);
    hub.push({ t: "bye", why: "token", reason: "not a paired device" });
    await local.pill.until((s) => s.signedOut !== undefined);
    await until(() => local.pill.otherItemCount(A) === null, 5_000, "forgotten");
  } finally {
    await local.close();
  }
});

test("a page of the tasks in no outcome says so on the wire, only when asked", async () => {
  const hub = playedHub(() => [welcome(900), ...whole(900, [], { [A]: 72 })]);
  const local = await start(hub.socket, "other-page");
  try {
    await caughtUp(local);
    await local.pill.until((s) => s.itemsPageNoOutcome === true);
    const page = await local.pill.itemsPage({ project: A, noOutcome: true, limit: 50 });
    assert.deepEqual([page.total, page.hasMore, page.held], [72, true, true]);
    assert.ok(local.engine.copy.get("item", id(40)), "taken into the copy");
    await local.pill.itemsPage({ project: A, noOutcome: false });
    const [alone, all] = hub.heard.gets.filter((g) => g.what === "items_page");
    assert.deepEqual(alone, { t: "get", req: alone!.req, what: "items_page", project: A, no_outcome: true, limit: 50 });
    assert.deepEqual(all, { t: "get", req: all!.req, what: "items_page", project: A });
  } finally {
    await local.close();
  }
});

test("on the real feed: a fresh device at Home knows the count, follows it, closes one, and reads those tasks past an outcome's", async () => {
  const hub = await StandIn.start();
  try {
    const project = (await hub.ask("project", { name: "Launch" })).id as string;
    const outcome = (await hub.ask("outcome", { project, title: "Ship it" })).id as string;
    const file = (title: string, more: object = {}) => hub.made("item.file", { project, title, closes_on: { kind: "manual" }, ...more });
    for (let n = 0; n < 60; n++) await file(`In it ${n}`, { outcome });
    const [one] = [await file("Loose one"), await file("Loose two")];
    // Home on screen: the working set holds none of the project's tasks (none claimed, stuck or on a member).
    const local = await startLocal({ url: hub.url, token: hub.token, disk: new IdbDisk("other-real"), workingSet: true, project: null, ...quick });
    try {
      const { pill, engine } = local;
      await pill.until((s) => s.caughtUp);
      await until(() => pill.otherItemCount(project) === 2, 5_000, "the count");
      assert.equal(engine.copy.kind("item").size, 0, "the premise: no task held");
      const three = await file("Loose three");
      await until(() => pill.otherItemCount(project) === 3, 5_000, "one filed elsewhere");
      const page = await pill.itemsPage({ project, noOutcome: true });
      assert.deepEqual([page.total, page.hasMore], [3, false]);
      assert.deepEqual(new Set(page.rows.filter((r) => r.kind === "item").map((r) => r.row.title)), new Set(["Loose one", "Loose two", "Loose three"]));

      const seen: number[] = [];
      pill.watchOtherItemCounts((counts) => seen.push(counts?.[project] ?? 0));
      assert.equal((await pill.send("item.close", { item: three, proof: { kind: "manual", note: "done" } }).answer).ok, true);
      assert.equal((await pill.send("item.move", { item: one!, outcome }).answer).ok, true);
      await until(() => !pill.pending("item", one!) && pill.otherItemCount(project) === 1, 5_000, "closed one, moved one");
      await settled();
      assert.deepEqual(seen, [2, 1], "each once, never twice nor back");
      await assert.rejects(pill.itemsPage({ project, outcome, noOutcome: true }), /either an outcome or no_outcome/);
    } finally {
      await local.close();
    }
  } finally {
    await hub.stop();
  }
});
