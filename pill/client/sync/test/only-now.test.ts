// Commands that mean what they say only as they are pressed (`onlyNow`): an update of the hub and its machines started;
// the desktop app that runs the hub updated, restarted, or its restart called off, from another screen. One goes on the
// line there is, or one that comes within a moment, and never again: not on a later line, nor after a reload; and the
// screen is told what became of it.

import "fake-indexeddb/auto";
import { test } from "node:test";
import assert from "node:assert/strict";
import { inflateSync } from "fflate";

import { IdbDisk, keptOffDevice, onlyNow } from "../src/disk.js";
import { VERSION } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import type { Local } from "../src/local.js";
import type { Pacer } from "../src/pace.js";
import { until } from "./hub.js";
import { sleep } from "./util.js";

const PRESSES = ["fleet.update_start", "fleet.desktop_update", "fleet.desktop_restart", "fleet.desktop_cancel_restart"];
/** As `ONLY_NOW_FOR` in the engine, and some. */
const MOMENT = 4_000;

interface Fake {
  readyState: number;
  /** The commands sent on it, by name. */
  cmds: Array<{ id: string; name: string }>;
  /** How often it was asked whether the hub is there. */
  pings: number;
  open(): void;
  hear(frame: Record<string, unknown>): void;
  drop(): void;
}

/** WebSockets that open, hear and drop only when told. */
function sockets() {
  const made: Fake[] = [];
  class Made implements Fake {
    static readonly CONNECTING = 0;
    static readonly OPEN = 1;
    static readonly CLOSING = 2;
    static readonly CLOSED = 3;
    readyState = 0;
    bufferedAmount = 0;
    binaryType = "blob";
    cmds: Array<{ id: string; name: string }> = [];
    pings = 0;
    onopen: ((e: unknown) => void) | null = null;
    onmessage: ((e: unknown) => void) | null = null;
    onclose: ((e: unknown) => void) | null = null;
    onerror: ((e: unknown) => void) | null = null;
    constructor(readonly url: string) {
      made.push(this);
    }
    send(data: Uint8Array) {
      if (this.readyState !== 1) throw new Error("the socket is not open");
      const body = data.subarray(2);
      const frame = JSON.parse(new TextDecoder().decode(data[1] ? inflateSync(body) : body));
      if (frame.t === "cmd") this.cmds.push({ id: frame.id, name: frame.name });
      if (frame.t === "ping") this.pings++;
    }
    close() {
      this.readyState = 3;
    }
    open() {
      this.readyState = 1;
      this.onopen?.({ type: "open" });
    }
    hear(frame: Record<string, unknown>) {
      const body = new TextEncoder().encode(JSON.stringify(frame));
      const bytes = new Uint8Array(body.length + 2);
      bytes[0] = VERSION;
      bytes.set(body, 2);
      this.onmessage?.({ data: bytes.buffer });
    }
    drop() {
      this.readyState = 3;
      this.onclose?.({ type: "close", code: 1006, reason: "" });
    }
  }
  return { made, Socket: Made as unknown as typeof WebSocket };
}

async function on(name: string, run: (on: { local: Local; made: Fake[]; disk: IdbDisk }) => Promise<void>) {
  const { made, Socket } = sockets();
  const disk = new IdbDisk(name);
  const local = await startLocal({ url: "ws://hub.tail/feed", token: "t", socket: Socket, disk, locks: null, waitFirst: 20, waitMost: 40, dialMost: 60_000 });
  try {
    await until(() => made.length === 1, 5_000, "the first dial");
    await run({ local, made, disk });
  } finally {
    await local.close();
  }
}

/** What became of a command, as its screen hears it. */
const said = async (sent: { answer: Promise<{ ok: boolean; reason?: string }> }) => {
  const a = await sent.answer;
  return a.ok ? "done" : a.reason;
};

test("what means something only as it is pressed is named, and never written to the device", () => {
  for (const name of PRESSES) assert.deepEqual([onlyNow(name), keptOffDevice(name, {})], [true, true], name);
  for (const name of ["fleet.update_cancel", "fleet.update_pause", "thread.send"]) assert.deepEqual([onlyNow(name), keptOffDevice(name, {})], [false, false], name);
});

test("pressed with no line, each is said to be offline after a moment, and goes on no line that comes later", async () => {
  await on("only-now-offline", async ({ local, made, disk }) => {
    const from = Date.now();
    const pressed = PRESSES.map((name) => said(local.pill.send(name, {})));
    const kept = local.pill.send("thread.rename", { thread: "thr_01MAV2SW000000000000000001", title: "Kept" });
    assert.deepEqual(await Promise.all(pressed), PRESSES.map(() => "offline"));
    const took = Date.now() - from;
    assert.ok(took >= MOMENT - 50 && took < MOMENT + 2_000, `said after ${took} ms`);
    assert.deepEqual((await disk.loadOutbox()).map((c) => c.name), ["thread.rename"], "none was written down");
    made.at(-1)!.open();
    await until(() => made.at(-1)!.cmds.length > 0, 5_000, "what waited");
    await sleep(100);
    assert.deepEqual(made.at(-1)!.cmds.map((c) => c.name), ["thread.rename"], "an ordinary command alone went");
    made.at(-1)!.hear({ t: "done", id: made.at(-1)!.cmds[0]!.id, rev: 0, output: { kind: "done" } });
    assert.equal(await said(kept), "done");
  });
});

test("pressed while the line is dialled, it goes as the line opens, once, and is answered", async () => {
  await on("only-now-dialling", async ({ local, made }) => {
    const pressed = local.pill.send("fleet.desktop_cancel_restart", {});
    await sleep(300);
    const line = made.at(-1)!;
    line.open();
    await until(() => line.cmds.length === 1, 5_000, "it goes");
    line.hear({ t: "done", id: line.cmds[0]!.id, rev: 0, output: { kind: "done" } });
    assert.equal(await said(pressed), "done");
    await sleep(MOMENT + 200);
    assert.equal(line.cmds.length, 1, "its moment over, nothing more comes of it");
  });
});

test("gone and its answer lost with the line, it is said at once, and never goes again", async () => {
  await on("only-now-dropped", async ({ local, made }) => {
    const first = made.at(-1)!;
    first.open();
    await sleep(20);
    const pressed = PRESSES.map((name) => said(local.pill.send(name, {})));
    const kept = local.pill.send("thread.rename", { thread: "thr_01MAV2SW000000000000000001", title: "Again" });
    await until(() => first.cmds.length === PRESSES.length + 1, 5_000, "all go");
    const from = Date.now();
    first.drop();
    assert.deepEqual(await Promise.all(pressed), PRESSES.map(() => "the line dropped"));
    assert.ok(Date.now() - from < 1_000, "at once");
    await until(() => made.length > 1, 5_000, "dialled again");
    const next = made.at(-1)!;
    next.open();
    await until(() => next.cmds.length > 0, 5_000, "the ordinary one again");
    await sleep(100);
    assert.deepEqual(next.cmds.map((c) => c.name), ["thread.rename"]);
    next.hear({ t: "done", id: next.cmds[0]!.id, rev: 0, output: { kind: "done" } });
    assert.equal(await said(kept), "done");
  });
});

test("on an engine that stopped dialling, it is said to be offline at once", async () => {
  await on("only-now-stopped", async ({ local }) => {
    local.engine.line.stop("the hub's key changed");
    await until(() => local.engine.line.state === "stopped");
    const from = Date.now();
    assert.equal(await said(local.pill.send("fleet.desktop_restart", {})), "offline");
    assert.ok(Date.now() - from < 1_000);
  });
});

/** The day's clock moved on by `ms` while `run` goes, and no timer with it: as a device that slept wakes. */
async function slept(ms: number, run: () => Promise<void>) {
  const now = Date.now;
  Date.now = () => now.call(Date) + ms;
  try {
    await run();
  } finally {
    Date.now = now;
  }
}
const HOURS = 3 * 60 * 60_000;

test("the device slept while one waited for a line: its moment is over by the clock, whatever its timer says, and it never goes", async () => {
  await on("only-now-slept", async ({ local, made }) => {
    const pressed = PRESSES.map((name) => said(local.pill.send(name, {})));
    const kept = local.pill.send("thread.rename", { thread: "thr_01MAV2SW000000000000000001", title: "Kept" });
    await sleep(200);
    await slept(HOURS, async () => {
      const from = performance.now();
      const line = made.at(-1)!;
      line.open();
      assert.deepEqual(await Promise.all(pressed), PRESSES.map(() => "offline"));
      assert.ok(performance.now() - from < 1_000, "said as the line opens, before its timer");
      await until(() => line.cmds.length > 0, 5_000, "what waited");
      await sleep(100);
      assert.deepEqual(line.cmds.map((c) => c.name), ["thread.rename"], "an ordinary command alone went");
      line.hear({ t: "done", id: line.cmds[0]!.id, rev: 0, output: { kind: "done" } });
      assert.equal(await said(kept), "done");
    });
  });
});

/** The engine's pacer, as on a line through a relay that holds all it may. */
const fullRelay = (local: Local) => {
  const { pacer } = local.engine as unknown as { pacer: Pacer<unknown> };
  pacer.reset(true);
  assert.equal(pacer.offer("upload", pacer.messageMost, { frame: {}, bytes: new Uint8Array() }), "go");
  return pacer;
};

test("the device slept while one waited its turn through a relay: it does not go once there is room, and what waited behind it does", async () => {
  await on("only-now-slept-turn", async ({ local, made }) => {
    const line = made.at(-1)!;
    line.open();
    await sleep(20);
    const pacer = fullRelay(local);
    const pressed = PRESSES.map((name) => said(local.pill.send(name, {})));
    const kept = local.pill.send("thread.rename", { thread: "thr_01MAV2SW000000000000000001", title: "Kept" });
    await until(() => pacer.waiting === PRESSES.length + 1, 5_000, "all wait");
    await slept(HOURS, async () => {
      pacer.answered("upload");
      assert.deepEqual(await Promise.all(pressed), PRESSES.map(() => "offline"));
      await until(() => line.cmds.length > 0, 5_000, "what waited behind them");
      assert.deepEqual(line.cmds.map((c) => c.name), ["thread.rename"]);
      line.hear({ t: "done", id: line.cmds[0]!.id, rev: 0, output: { kind: "done" } });
      assert.equal(await said(kept), "done");
      assert.equal(pacer.inFlight, 0, "nothing is held for what never went");
    });
  });
});

test("sent on a line that is dead and not known to be, it is said to have been lost in seconds; on one that answers, it waits", async () => {
  await on("only-now-dead-line", async ({ local, made }) => {
    const line = local.engine.line as unknown as { heard: number; opts: { probeMost?: number } };
    line.opts.probeMost = 300;
    const first = made.at(-1)!;
    first.open();
    await sleep(20);
    // Silent a while already: asked as the press goes.
    line.heard = Date.now() - 10_000;
    let from = Date.now();
    assert.equal(await said(local.pill.send("fleet.desktop_cancel_restart", {})), "the line dropped");
    assert.ok(Date.now() - from < 1_500, `said after ${Date.now() - from} ms`);
    assert.equal(first.pings, 1);
    // Heard from just before it died: asked a moment after.
    await until(() => made.length === 2, 5_000, "dialled again");
    const second = made.at(-1)!;
    second.open();
    await sleep(20);
    from = Date.now();
    assert.equal(await said(local.pill.send("fleet.desktop_restart", {})), "the line dropped");
    assert.ok(Date.now() - from < 4_000, `said after ${Date.now() - from} ms`);
    // The hub is there and takes its time (it reads the build): the press is left to it.
    await until(() => made.length === 3, 5_000, "dialled again");
    const third = made.at(-1)!;
    third.open();
    await sleep(20);
    const pressed = local.pill.send("fleet.desktop_restart", {});
    await until(() => third.pings === 1, 5_000, "asked");
    third.hear({ t: "pong", n: 1 });
    await sleep(600);
    assert.equal(made.length, 3, "the line stands");
    third.hear({ t: "done", id: third.cmds[0]!.id, rev: 0, output: { kind: "done" } });
    assert.equal(await said(pressed), "done");
  });
});

test("signed out while one waits, its wait is over with it", async () => {
  await on("only-now-signed-out", async ({ local, made }) => {
    const line = made.at(-1)!;
    line.open();
    await sleep(20);
    fullRelay(local);
    const pressed = said(local.pill.send("fleet.desktop_restart", {}));
    const engine = local.engine as unknown as { onlyNowWaits: Map<string, unknown>; signOut(reason: string): void };
    await until(() => engine.onlyNowWaits.size === 1, 5_000, "it waits");
    engine.signOut("this device was signed out");
    assert.equal(await pressed, "this device was signed out");
    assert.equal(engine.onlyNowWaits.size, 0);
    assert.deepEqual(line.cmds, []);
  });
});

// What carries a secret waits for its line's welcome, and every command made after it waits behind it
// (`cmdWaitsForWelcome`): a press among those too.
const WELCOME = { t: "welcome", member: "m", rev: 0, batch_ms: 10, screenful: 10, warm_most: 1, version: VERSION, features: [] };
const secret = (local: Local) => local.pill.send("vault.settings_unlock", { password: "p" });

test("behind a secret that waits for the welcome, one goes after it once welcomed, once; and none goes once its moment is over", async () => {
  await on("only-now-behind-secret", async ({ local, made }) => {
    const line = made.at(-1)!;
    line.open();
    await sleep(20);
    void secret(local).answer.catch(() => {});
    const pressed = local.pill.send("fleet.desktop_restart", {});
    await sleep(100);
    assert.equal(line.cmds.length, 0, "neither before the welcome");
    line.hear(WELCOME);
    await until(() => line.cmds.length === 2, 5_000, "both go");
    assert.deepEqual(line.cmds.map((c) => c.name), ["vault.settings_unlock", "fleet.desktop_restart"]);
    line.hear({ t: "done", id: line.cmds[1]!.id, rev: 0, output: { kind: "done" } });
    assert.equal(await said(pressed), "done");
  });
  await on("only-now-behind-secret-late", async ({ local, made }) => {
    const line = made.at(-1)!;
    line.open();
    await sleep(20);
    void secret(local).answer.catch(() => {});
    const pressed = said(local.pill.send("fleet.desktop_restart", {}));
    await sleep(100);
    await slept(HOURS, async () => {
      const from = performance.now();
      line.hear(WELCOME);
      assert.equal(await pressed, "offline");
      assert.ok(performance.now() - from < 1_000, "said at the welcome, before its timer");
      await until(() => line.cmds.length > 0, 5_000, "the secret");
      await sleep(100);
      assert.deepEqual(line.cmds.map((c) => c.name), ["vault.settings_unlock"]);
    });
  });
});

test("gone on a line that dropped, with a secret made before it: the secret goes again once welcomed, the press never", async () => {
  await on("only-now-dropped-behind-secret", async ({ local, made }) => {
    const first = made.at(-1)!;
    first.open();
    await sleep(20);
    first.hear(WELCOME);
    await sleep(20);
    void secret(local).answer.catch(() => {});
    const pressed = said(local.pill.send("fleet.desktop_restart", {}));
    await until(() => first.cmds.length === 2, 5_000, "both go");
    first.drop();
    assert.equal(await pressed, "the line dropped");
    await until(() => made.length > 1, 5_000, "dialled again");
    const next = made.at(-1)!;
    next.open();
    await sleep(50);
    assert.equal(next.cmds.length, 0, "nothing before the welcome");
    next.hear(WELCOME);
    await until(() => next.cmds.length > 0, 5_000, "the secret again");
    await sleep(100);
    assert.deepEqual(next.cmds.map((c) => c.name), ["vault.settings_unlock"]);
  });
});
