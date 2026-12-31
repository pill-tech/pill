// Notifications on the line (`notifications_v1`): the hello says the feature, a hub that welcomes with it is told
// this device's focus and push registration (again on every welcome, the newest of each), and its `notify` and
// `notify_dismiss` frames reach the page. A hub that does not speak it is told nothing of either.

import { test } from "node:test";
import assert from "node:assert/strict";

import { FEATURES, VERSION } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import { until } from "./hub.js";
import { sleep } from "./util.js";

type Said = { t: string; [k: string]: unknown };

function fakeHub(features: string[]) {
  const hub = {
    said: [] as Said[],
    welcomes: 0,
    open: null as null | { push(body: object): void; drop(): void },
  };
  const frame = (body: object) => {
    const json = new TextEncoder().encode(JSON.stringify(body));
    const out = new Uint8Array(json.length + 2);
    out[0] = VERSION;
    out.set(json, 2);
    return out.buffer;
  };
  class Socket {
    binaryType = "arraybuffer";
    readyState = 0;
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: ArrayBuffer }) => void) | null = null;
    onclose: ((event: { code: number; reason: string }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor(public url: string) {
      setTimeout(() => {
        this.readyState = 1;
        hub.open = {
          push: (body) => this.onmessage?.({ data: frame(body) }),
          drop: () => this.close(1006, "dropped"),
        };
        this.onopen?.();
      }, 0);
    }
    send(data: Uint8Array) {
      const said = JSON.parse(new TextDecoder().decode(data.subarray(2))) as Said;
      hub.said.push(said);
      if (said.t !== "hello") return;
      hub.welcomes++;
      const welcome = frame({ t: "welcome", member: "m", rev: 0, batch_ms: 10, screenful: 10, warm_most: 1, version: VERSION, features });
      setTimeout(() => this.onmessage?.({ data: welcome }), 0);
    }
    close(code = 1000, reason = "") {
      if (this.readyState === 3) return;
      this.readyState = 3;
      setTimeout(() => this.onclose?.({ code, reason }), 0);
    }
  }
  return { hub, socket: Socket as unknown as typeof WebSocket };
}

const reg = { provider: "apns" as const, environment: "sandbox" as const, device_token: "tok-1", push_public_key: "key-1", topic: "dev.pill.app" };

test("the hello says notifications_v1", () => {
  assert.ok(FEATURES.includes("notifications_v1"));
  assert.ok(FEATURES.includes("notification_channels_v1"), "in-app and push apart, a feature of its own");
});

test("focus and the push registration reach a hub that speaks notifications_v1, and again after a drop", async () => {
  const { hub, socket } = fakeHub(["notifications_v1"]);
  const { pill, engine, close } = await startLocal({ url: "ws://127.0.0.1:9/feed", token: "t", socket, waitFirst: 20, waitMost: 200, dialMost: 1_000, healthz: null });
  try {
    await until(() => engine.welcomes >= 1 && pill.status.line === "open", 10_000, "the first welcome");
    const hello = hub.said.find((f) => f.t === "hello") as { features?: string[] } | undefined;
    assert.ok(hello?.features?.includes("notifications_v1"), "the hello names the feature");
    assert.equal(engine.notificationsV1, true);

    pill.sendFocus(true, "desktop");
    pill.registerPush(reg);
    await until(() => hub.said.some((f) => f.t === "register_push"), 2_000, "the registration said");
    assert.deepEqual(hub.said.find((f) => f.t === "focus"), { t: "focus", focused: true, surface: "desktop" });
    assert.deepEqual(hub.said.find((f) => f.t === "register_push"), { t: "register_push", ...reg });

    // The newest focus is what a new line is told.
    pill.sendFocus(false, "desktop");
    await until(() => hub.said.filter((f) => f.t === "focus").length >= 2, 2_000, "the second focus");
    hub.said.length = 0;
    hub.open!.drop();
    await until(() => engine.welcomes >= 2 && hub.said.some((f) => f.t === "register_push"), 5_000, "said again after the drop");
    const focus = hub.said.filter((f) => f.t === "focus");
    assert.deepEqual(focus, [{ t: "focus", focused: false, surface: "desktop" }]);
    assert.equal(hub.said.filter((f) => f.t === "register_push").length, 1);

    // Taken back: said once, and not said again on the next welcome.
    pill.unregisterPush();
    await until(() => hub.said.some((f) => f.t === "unregister_push"), 2_000, "the unregister said");
    hub.said.length = 0;
    hub.open!.drop();
    await until(() => engine.welcomes >= 3 && hub.said.some((f) => f.t === "focus"), 5_000, "the third welcome");
    assert.equal(hub.said.filter((f) => f.t === "register_push").length, 0);
  } finally {
    await close();
  }
});

test("notify and notify_dismiss frames reach the page", async () => {
  const { hub, socket } = fakeHub(["notifications_v1"]);
  const { pill, engine, close } = await startLocal({ url: "ws://127.0.0.1:9/feed", token: "t", socket, waitFirst: 20, waitMost: 200, dialMost: 1_000, healthz: null });
  try {
    await until(() => engine.welcomes >= 1 && pill.status.line === "open", 10_000, "the first welcome");
    const notes: unknown[] = [];
    const gone: unknown[] = [];
    const off1 = pill.onNotify((f) => notes.push(f));
    const off2 = pill.onNotifyDismiss((f) => gone.push(f));
    hub.open!.push({ t: "notify", v: 1, id: "n1", kind: "thread_done", title: "Done", body: "It finished", deep_link: "pill://thread/t1", collapse_id: "thread:t1", badge: 2 });
    hub.open!.push({ t: "notify_dismiss", collapse_id: "thread:t1", badge: 1 });
    await until(() => notes.length === 1 && gone.length === 1, 2_000, "both handed on");
    assert.deepEqual(notes[0], { v: 1, id: "n1", kind: "thread_done", title: "Done", body: "It finished", deep_link: "pill://thread/t1", collapse_id: "thread:t1", badge: 2 });
    assert.deepEqual(gone[0], { collapse_id: "thread:t1", badge: 1 });
    off1();
    off2();
    hub.open!.push({ t: "notify", v: 1, id: "n2", kind: "thread_done" });
    await sleep(50);
    assert.equal(notes.length, 1, "no listener after unlisten");
  } finally {
    await close();
  }
});

test("a hub without notifications_v1 is told neither focus nor a push registration", async () => {
  const { hub, socket } = fakeHub([]);
  const { pill, engine, close } = await startLocal({ url: "ws://127.0.0.1:9/feed", token: "t", socket, waitFirst: 20, waitMost: 200, dialMost: 1_000, healthz: null });
  try {
    await until(() => engine.welcomes >= 1 && pill.status.line === "open", 10_000, "the first welcome");
    assert.equal(engine.notificationsV1, false);
    pill.sendFocus(true);
    pill.registerPush(reg);
    pill.unregisterPush();
    await sleep(100);
    assert.deepEqual(hub.said.filter((f) => ["focus", "register_push", "unregister_push"].includes(f.t)), []);
  } finally {
    await close();
  }
});
