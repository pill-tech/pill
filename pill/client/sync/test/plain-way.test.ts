// The Android app's way to a hub over plain `http` and `ws` (`plainWay.ts`): which addresses take the app's bridge, what
// it is asked, and that every request of a page or a worker is.

import { test } from "node:test";
import assert from "node:assert/strict";
import { carryPlain, plainWayOf, throughPlainWay } from "../src/index.js";
import type { Asks } from "../src/plainWay.js";

const way = { port: 40123, token: "ab".repeat(32) };
const at = `127.0.0.1:40123/h/${way.token}`;

test("a plain address off the phone goes through the bridge, whole; any other is asked as it is", () => {
  for (const [url, to] of [
    ["http://192.168.1.20:7420/pill.json", `http://${at}/192.168.1.20:7420/pill.json`],
    ["ws://100.64.0.10:7420/", `ws://${at}/100.64.0.10:7420/`],
    ["ws://100.64.0.10:7420", `ws://${at}/100.64.0.10:7420/`],
    ["http://100.64.0.10/files/stream/ab?x=%20&y=1#z", `http://${at}/100.64.0.10:80/files/stream/ab?x=%20&y=1`],
    ["ws://[FD7A:115C:A1E0::1]:7420/e2e", `ws://${at}/[fd7a:115c:a1e0::1]:7420/e2e`],
    // Where it may go is the bridge's to say.
    ["http://hub.example.com/x", `http://${at}/hub.example.com:80/x`],
  ] as const) {
    assert.equal(throughPlainWay(url, way), to, url);
    assert.equal(throughPlainWay(new URL(url), way), to, url);
  }
  for (const url of ["https://hub.example.com/x", "wss://100.64.0.10/", "http://127.0.0.1:7420/", "ws://localhost:7420/", `http://${at}/10.0.0.1:80/`, "http://user:pw@10.0.0.1/", "blob:http://10.0.0.1/x", "data:,x", "capacitor://localhost/", "not an address", ""]) {
    assert.equal(throughPlainWay(url, way), null, url);
  }
});

test("only a whole answer names a bridge", () => {
  assert.deepEqual(plainWayOf({ ...way, more: 1 }), way);
  for (const bad of [null, undefined, "x", {}, { port: 1 }, { ...way, port: -1 }, { ...way, port: NaN }, { ...way, token: "" }, { ...way, token: way.token.slice(1) }, { ...way, token: `${way.token}0` }]) assert.equal(plainWayOf(bad), null);
});

test("every fetch and web socket of a scope takes it, and says the hub's address", async () => {
  const asked: string[] = [];
  const dialled: [string, unknown[]][] = [];
  class Socket {
    static readonly OPEN = 1;
    readonly url: string;
    constructor(...args: [string | URL, unknown?]) {
      this.url = String(args[0]);
      dialled.push([this.url, args.slice(1)]);
    }
    send() {
      return "sent";
    }
  }
  const scope = {
    fetch(this: unknown, input: unknown, init?: RequestInit) {
      assert.equal(this, scope, "called on its own scope");
      asked.push(`${input instanceof Request ? `Request ${input.method} ${input.url}` : String(input)} ${init?.method ?? ""}`.trim());
      return Promise.resolve(new Response("ok"));
    },
    WebSocket: Socket,
  } as unknown as Asks;
  carryPlain(scope, way);
  const { fetch: once, WebSocket: Once } = scope;
  carryPlain(scope, { ...way, port: 1 });
  assert.ok(scope.fetch === once && scope.WebSocket === Once, "once a scope");

  await scope.fetch("http://10.0.0.1:7420/a", { method: "HEAD" });
  await scope.fetch(new URL("http://10.0.0.1:7420/b"));
  await scope.fetch(new Request("http://10.0.0.1:7420/c", { method: "PUT", body: "x" }));
  await scope.fetch("https://hub.example.com/d");
  assert.deepEqual(asked, [`http://${at}/10.0.0.1:7420/a HEAD`, `http://${at}/10.0.0.1:7420/b`, `Request PUT http://${at}/10.0.0.1:7420/c`, "https://hub.example.com/d"]);

  const plain = new scope.WebSocket("ws://10.0.0.1:7420/");
  const secure = new scope.WebSocket("wss://hub.example.com/", ["a"]);
  assert.deepEqual(dialled, [[`ws://${at}/10.0.0.1:7420/`, []], ["wss://hub.example.com/", [["a"]]]]);
  assert.deepEqual([plain.url, secure.url], ["ws://10.0.0.1:7420/", "wss://hub.example.com/"], "no token in an address read back");
  assert.ok(plain instanceof Socket && (plain as unknown as Socket).send() === "sent" && scope.WebSocket.OPEN === 1);
});
