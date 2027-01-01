// A project's closed tasks are read after this device's own closes and drops are answered for: a task closed here
// leaves the copy before the hub has the close, and the hub reads beside a line's commands, not after them, so a read
// sent at once could come back without the task. Driven without a hub: the line's sends are kept, and the hub's frames
// are read in by hand. Signing out, dialling again and a relaunch run on the real line, over a socket the test plays.

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";

import { IdbDisk } from "../src/disk.js";
import { Engine } from "../src/engine.js";
import type { Locks } from "../src/engine.js";
import { VERSION } from "../src/frames.js";
import type { ClientFrame, HubFrame, Row } from "../src/frames.js";
import type { ToPage } from "../src/protocol.js";
import { until } from "./hub.js";

const SIZE = { wire: 0, json: 0, heard: 0, readMs: 0 };
const PROJECT = "prj_0706167696E670000000000000";
const OTHER = "prj_0706167696E670000000000009";
const A = "itm_0706167696E670000000000001";
const B = "itm_0706167696E670000000000002";
/** In the project `OTHER`; the two above are in `PROJECT`. */
const C = "itm_0706167696E670000000000003";
/** In `PROJECT`, and not among the tasks the hub sends first. */
const D = "itm_0706167696E670000000000004";

const task = (id: string): Row => ({ id, project: id === C ? OTHER : PROJECT, state: "open", title: id, closes_on: { kind: "manual" }, holder: { kind: "none" }, rev: 1, created_rev: 1 });
const TASKS = { t: "rows", reset: ["core", "open"], changes: [A, B, C].map((id) => ({ change: "put", row: { kind: "item", row: task(id) } })) };
const close = (engine: Engine, id: string, item: string) => engine.command(id, "item.close", { item, proof: { kind: "manual", note: "Done" } });
const repliesOf = (posted: ToPage[]) => posted.filter((m): m is Extract<ToPage, { op: "reply" }> => m.op === "reply").map((r) => [r.req, (r as { failed?: string }).failed]);

function rig() {
  const sent: ClientFrame[] = [];
  const posted: ToPage[] = [];
  const engine = new Engine({ url: "ws://127.0.0.1:1/", token: "t", post: (m) => posted.push(m), offline: true, locks: null, saveEvery: 60_000 });
  // The line is never dialled: it says it is open, and what it would send is kept.
  let open = true;
  Object.defineProperty(engine.line, "open", { get: () => open });
  (engine.line as unknown as { send(f: ClientFrame): boolean }).send = (f) => (open ? (sent.push(f), true) : false);
  engine.ready = true;
  const inside = engine as unknown as { frame(f: HubFrame, s: typeof SIZE): void; lineState(s: string): void };
  const read = (f: unknown) => inside.frame(f as HubFrame, SIZE);
  read(TASKS);
  assert.ok(engine.read("item", A), "the copy holds the task");
  return {
    engine,
    read,
    close: (id: string, item: string) => close(engine, id, item),
    ask: (req: number, project = PROJECT) => engine.handle({ op: "closed_items", req, project }),
    reads: (project = PROJECT) => sent.filter((f) => f.t === "get" && f.what === "closed_items" && f.project === project).length,
    replies: () => repliesOf(posted),
    drop() {
      open = false;
      inside.lineState("offline");
    },
  };
}

test("with nothing closed here, or another command waiting, the closed tasks are read at once", () => {
  const { engine, ask, reads } = rig();
  try {
    ask(1);
    assert.equal(reads(), 1);
    engine.command("c1", "item.hold", { item: A, holder: { kind: "none" } });
    ask(2);
    assert.equal(reads(), 2, "a task handed on takes nothing away");
  } finally {
    engine.stop();
  }
});

test("a task closed here: its read goes once the hub has taken the close, never before", () => {
  const { engine, read, close, ask, reads } = rig();
  try {
    close("c1", A);
    assert.equal(engine.read("item", A), undefined, "gone from the copy at once");
    ask(1);
    assert.equal(reads(), 0, "held while the close is on its way");
    read({ t: "done", id: "c1", rev: 5 });
    assert.equal(reads(), 1);
    // Its rows not here yet, the close is still drawn: the hub has it, so a read now waits for nothing.
    ask(2);
    assert.equal(reads(), 2);
  } finally {
    engine.stop();
  }
});

test("a drop, and a close refused, let the read go too; a read waits for every one made before it", () => {
  const { engine, read, close, ask, reads } = rig();
  try {
    engine.command("c1", "item.drop", { item: A, note: "Not needed" });
    close("c2", B);
    ask(1);
    read({ t: "done", id: "c1", rev: 5 });
    assert.equal(reads(), 0, "the second is still on its way");
    read({ t: "refused", id: "c2", reason: "no", rejected: { why: "refused" } });
    assert.equal(reads(), 1);
    assert.ok(engine.read("item", B), "refused: back in the copy");

    close("c3", B);
    ask(2);
    engine.command("c4", "item.drop", { item: B, note: "Not needed" });
    read({ t: "done", id: "c3", rev: 6 });
    assert.equal(reads(), 2, "not held for a drop of a task the hub has closed");
  } finally {
    engine.stop();
  }
});

test("the line dropping fails a read that waits, as it fails one sent; offline it fails at once", () => {
  const { engine, close, ask, reads, replies, drop } = rig();
  try {
    close("c1", A);
    ask(1);
    assert.deepEqual(replies(), []);
    drop();
    assert.deepEqual(replies(), [[1, "the line dropped"]]);
    ask(2);
    assert.deepEqual(replies()[1], [2, "offline"]);
    assert.equal(reads(), 0);
  } finally {
    engine.stop();
  }
});

test("a task closed then dropped, its close refused: the read waits on for the drop, which takes the task now", () => {
  for (const askedFirst of [false, true]) {
    const { engine, read, close, ask, reads } = rig();
    try {
      close("c1", A);
      if (askedFirst) ask(1);
      engine.command("c2", "item.drop", { item: A, note: "Not needed" });
      if (!askedFirst) ask(1);
      read({ t: "refused", id: "c1", reason: "no", rejected: { why: "refused" } });
      assert.equal(engine.read("item", A), undefined, "still gone: the drop draws it so");
      assert.equal(reads(), 0, "held while the drop is on its way");
      read({ t: "done", id: "c2", rev: 5 });
      assert.equal(reads(), 1, "sent once");
    } finally {
      engine.stop();
    }
  }
});

test("a close in one project holds up no other project's read, asked before or let go after", () => {
  const { engine, read, close, ask, reads } = rig();
  try {
    close("c1", A);
    ask(1, OTHER);
    assert.equal(reads(OTHER), 1, "nothing is closed in the other project");
    close("c2", C);
    ask(2, OTHER);
    ask(3);
    assert.deepEqual([reads(OTHER), reads()], [1, 0], "each waits for its own project's");
    read({ t: "done", id: "c2", rev: 5 });
    assert.deepEqual([reads(OTHER), reads()], [2, 0]);
    read({ t: "done", id: "c1", rev: 6 });
    assert.deepEqual([reads(OTHER), reads()], [2, 1]);
  } finally {
    engine.stop();
  }
});

// --- The real line, over a socket the test plays. ---

/** The hub's end of each dial: it welcomes every hello and says nothing more until the test does. */
function hubEnd() {
  const dials: Array<{ said: ClientFrame[]; say(f: object): void; close(code: number, reason: string): void }> = [];
  class Socket {
    binaryType = "arraybuffer";
    readyState = 0;
    bufferedAmount = 0;
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: ArrayBuffer }) => void) | null = null;
    onclose: ((event: { code: number; reason: string }) => void) | null = null;
    onerror: (() => void) | null = null;
    readonly said: ClientFrame[] = [];
    constructor() {
      dials.push({ said: this.said, say: (f) => this.say(f), close: (code, reason) => this.end(code, reason) });
      setTimeout(() => {
        this.readyState = 1;
        this.onopen?.();
      }, 0);
    }
    send(data: Uint8Array) {
      const frame = JSON.parse(new TextDecoder().decode(data.subarray(2))) as ClientFrame;
      this.said.push(frame);
      if (frame.t === "hello") setTimeout(() => this.say({ t: "welcome", member: "m", rev: 0, batch_ms: 10, screenful: 10, warm_most: 1, version: VERSION }), 0);
    }
    say(f: object) {
      const json = new TextEncoder().encode(JSON.stringify(f));
      const out = new Uint8Array(json.length + 2);
      out[0] = VERSION;
      out.set(json, 2);
      this.onmessage?.({ data: out.buffer });
    }
    end(code: number, reason: string) {
      this.readyState = 3;
      this.onclose?.({ code, reason });
    }
    close() {
      this.readyState = 3;
    }
  }
  return { dials, socket: Socket as unknown as typeof WebSocket };
}

/** What a dial was sent of the commands and the closed-task reads, in order. */
const upOf = (said: ClientFrame[]) => said.flatMap((f) => (f.t === "cmd" ? [f.id] : f.t === "get" && f.what === "closed_items" ? ["read"] : []));

/** An engine on the real line. `on(n)`: its `n`th dial (from 1), once welcomed. */
function online(disk?: IdbDisk, locks: Locks | null = null) {
  const { dials, socket } = hubEnd();
  const posted: ToPage[] = [];
  const engine = new Engine({ url: "ws://127.0.0.1:9/feed", token: "t", socket, post: (m) => posted.push(m), locks, waitFirst: 10, waitMost: 20, saveEvery: 60_000, ...(disk ? { disk } : {}) });
  return {
    engine,
    dials,
    ask: (req: number, project = PROJECT) => engine.handle({ op: "closed_items", req, project }),
    replies: () => repliesOf(posted),
    async on(n: number) {
      await until(() => engine.welcomes >= n && engine.line.open, 5_000, `welcome ${n}`);
      return dials[n - 1]!;
    },
  };
}

for (const [how, signOut] of [
  ["the hub's `bye`", (hub) => hub.say({ t: "bye", why: "token", reason: "signed out" })],
  ["a close with 4001", (hub) => hub.close(4001, "signed out")],
] as Array<[string, (hub: ReturnType<typeof hubEnd>["dials"][number]) => void]>) {
  test(`signed out by ${how}: a read that waits fails once, and one after it at once`, async () => {
    const { engine, dials, ask, replies, on } = online();
    try {
      void engine.start();
      const hub = await on(1);
      hub.say(TASKS);
      close(engine, "c1", A);
      ask(1);
      assert.deepEqual(upOf(hub.said), ["c1"], "held");
      signOut(hub);
      assert.equal(engine.signedOut, "signed out");
      assert.deepEqual(replies(), [[1, "the line dropped"]]);
      ask(2);
      assert.deepEqual(replies(), [[1, "the line dropped"], [2, "offline"]]);
      assert.deepEqual(upOf(hub.said), ["c1"], "no read went");
      assert.equal(dials.length, 1);
    } finally {
      engine.stop();
    }
  });
}

test("the line dialled again: the close goes again, and the read asked again waits for its answer there", async () => {
  const { engine, ask, replies, on } = online();
  try {
    void engine.start();
    const first = await on(1);
    first.say(TASKS);
    close(engine, "c1", A);
    ask(1);
    first.close(1006, "");
    assert.deepEqual(replies(), [[1, "the line dropped"]]);
    const second = await on(2);
    ask(2);
    assert.deepEqual(upOf(second.said), ["c1"], "the close went again; the read waits");
    second.say({ t: "done", id: "c1", rev: 5 });
    assert.deepEqual(upOf(second.said), ["c1", "read"], "sent once, the first ask's never");
    assert.equal(replies().length, 1);
  } finally {
    engine.stop();
  }
});

/** A page that closes `A` and goes before the hub answers: the tasks and the close are left on the device `name`. */
async function leftWithClose(name: string) {
  const { engine, on } = online(new IdbDisk(name));
  try {
    void engine.start();
    (await on(1)).say(TASKS);
    close(engine, "c1", A);
    await engine.saveNow();
  } finally {
    engine.stop();
  }
  await engine.saveNow();
}

/** The device `name`, its second read (the tasks) held until `letGo`. */
function heldRest(name: string) {
  const disk = new IdbDisk(name);
  const loadRest = disk.loadRest.bind(disk);
  let letGo!: () => void;
  const gate = new Promise<void>((resolve) => (letGo = resolve));
  disk.loadRest = () => gate.then(loadRest);
  return { disk, letGo };
}

test("a relaunch with a close kept on the device: the read waits for it as for one made since", async () => {
  await leftWithClose("closed-relaunch");
  const { engine, ask, on } = online(new IdbDisk("closed-relaunch"));
  try {
    void engine.start();
    const hub = await on(1);
    // The line is dialled while the device's tasks are still being read: it may open first.
    await until(() => engine.copy.get("item", A) !== undefined, 5_000, "the copy back with the task");
    assert.equal(engine.read("item", A), undefined, "and the close still draws it gone");
    ask(1);
    assert.deepEqual(upOf(hub.said), ["c1"], "the kept close went; the read waits");
    hub.say({ t: "done", id: "c1", rev: 5 });
    assert.deepEqual(upOf(hub.said), ["c1", "read"]);
  } finally {
    engine.stop();
  }
});

test("a relaunch asked before the device's tasks are read: the read waits for the kept close all the same", async () => {
  await leftWithClose("closed-relaunch-early");
  const { disk, letGo } = heldRest("closed-relaunch-early");
  const { engine, ask, on } = online(disk);
  try {
    void engine.start();
    const hub = await on(1);
    assert.equal(engine.copy.get("item", A), undefined, "the tasks are not read yet");
    ask(1);
    assert.deepEqual(upOf(hub.said), ["c1"], "the kept close went; the read waits");
    hub.say({ t: "done", id: "c1", rev: 5 });
    assert.deepEqual(upOf(hub.said), ["c1", "read"], "sent once the hub has the close");
  } finally {
    letGo();
    engine.stop();
  }
});

test("a kept close whose task is not read yet holds every project's read, and its own project's alone once it is", async () => {
  await leftWithClose("closed-relaunch-other");
  const { disk, letGo } = heldRest("closed-relaunch-other");
  const { engine, ask, on } = online(disk);
  try {
    void engine.start();
    const hub = await on(1);
    ask(1, OTHER);
    assert.deepEqual(upOf(hub.said), ["c1"], "the task may be of any project");
    letGo();
    await until(() => engine.copy.get("item", A) !== undefined, 5_000, "the tasks read");
    ask(2, OTHER);
    assert.deepEqual(upOf(hub.said), ["c1", "read"], "the task is known to be of another project");
    ask(3);
    assert.deepEqual(upOf(hub.said), ["c1", "read"], "its own project's waits");
    hub.say({ t: "done", id: "c1", rev: 5 });
    assert.deepEqual(upOf(hub.said), ["c1", "read", "read", "read"]);
  } finally {
    letGo();
    engine.stop();
  }
});

test("a drop of a task the copy does not hold: the read waits for its answer, a refusal too", () => {
  const { engine, read, ask, reads } = rig();
  try {
    engine.command("c1", "item.drop", { item: D, note: "Not needed" });
    ask(1);
    assert.equal(reads(), 0);
    read({ t: "refused", id: "c1", reason: "no", rejected: { why: "refused" } });
    assert.equal(reads(), 1);
  } finally {
    engine.stop();
  }
});

test("the hub sends the task a close waits on: drawn gone at once, and only its own project's reads wait from then on", () => {
  const sends: Array<[string, object]> = [
    ["a batch", { t: "rows", from: 0, to: 2, changes: [{ change: "put", row: { kind: "item", row: { ...task(D), rev: 2 } } }] }],
    ["a catch-up", { t: "rows", changes: [{ change: "put", row: { kind: "item", row: task(D) } }] }],
  ];
  for (const [how, rows] of sends) {
    const { engine, read, close, ask, reads } = rig();
    try {
      close("c1", D);
      ask(1, OTHER);
      assert.equal(reads(OTHER), 0, `${how}: the task may be of any project`);
      read(rows);
      assert.ok(engine.copy.get("item", D), `${how}: the copy has the task`);
      assert.equal(engine.read("item", D), undefined, `${how}: drawn gone as it comes`);
      ask(2, OTHER);
      assert.equal(reads(OTHER), 1, `${how}: the task is known to be of another project`);
      ask(3);
      assert.equal(reads(), 0, `${how}: its own project's waits`);
      read({ t: "done", id: "c1", rev: 5 });
      assert.deepEqual([reads(OTHER), reads()], [2, 1], how);
    } finally {
      engine.stop();
    }
  }
});

/** The device `name`, its outbox's next writing afresh (`replaceOutbox`) held until `letGo`; `writing()`: it was asked for. */
function heldOutbox(name: string) {
  const disk = new IdbDisk(name);
  const replaceOutbox = disk.replaceOutbox.bind(disk);
  let letGo!: () => void;
  const gate = new Promise<void>((resolve) => (letGo = resolve));
  let asked = false;
  disk.replaceOutbox = (commands) => {
    asked = true;
    return gate.then(() => replaceOutbox(commands));
  };
  return { disk, letGo, writing: () => asked };
}

test("a launch whose first read failed: the read waits for the kept close while the outbox is still being written", async () => {
  await leftWithClose("closed-adopt-launch");
  const { disk, letGo, writing } = heldOutbox("closed-adopt-launch");
  disk.loadFirst = () => Promise.reject(new Error("the device could not be read"));
  const { engine, ask, on } = online(disk);
  try {
    void engine.start();
    const hub = await on(1);
    await until(() => writing() && upOf(hub.said).length > 0, 5_000, "the kept close sent, the outbox being written");
    ask(1);
    assert.deepEqual(upOf(hub.said), ["c1"], "the kept close went; the read waits");
    hub.say({ t: "done", id: "c1", rev: 5 });
    assert.deepEqual(upOf(hub.said), ["c1", "read"], "sent once the hub has the close");
  } finally {
    letGo();
    engine.stop();
  }
});

test("a tab that takes over: the read waits for the close the other left while the outbox is still being written", async () => {
  const { disk, letGo, writing } = heldOutbox("closed-adopt-takeover");
  // Another tab writes, until `take`.
  let take!: () => void;
  const gone = new Promise<void>((resolve) => (take = resolve));
  const locks: Locks = {
    async request(_name, options, fn) {
      if (options.ifAvailable) return fn(null);
      await gone;
      return fn({});
    },
  };
  const { engine, ask, on } = online(disk, locks);
  try {
    void engine.start();
    const hub = await on(1);
    hub.say(TASKS);
    await new IdbDisk("closed-adopt-takeover").putCommand({ n: 9, id: "c9", name: "item.close", args: { item: A, proof: { kind: "manual", note: "Done" } }, made: Date.now() });
    take();
    await until(() => writing() && upOf(hub.said).length > 0, 5_000, "the close left sent, the outbox being written");
    assert.equal(engine.read("item", A), undefined, "drawn gone");
    ask(1);
    assert.deepEqual(upOf(hub.said), ["c9"], "the close left went; the read waits");
    ask(2, OTHER);
    assert.deepEqual(upOf(hub.said), ["c9", "read"], "another project's does not");
    hub.say({ t: "done", id: "c9", rev: 5 });
    assert.deepEqual(upOf(hub.said), ["c9", "read", "read"]);
  } finally {
    letGo();
    engine.stop();
  }
});
