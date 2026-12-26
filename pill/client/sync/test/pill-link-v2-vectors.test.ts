// pill.link's version 2 (`PLK2`, AES-256-GCM) against the vectors the Rust side is pinned to
// (pill/vendor/pill-link/web/test/vectors-v2.json): the same hello, session and sealed bytes from the same secrets.
// Version 1's are in relay.test.ts; the fallbacks and a hub made up from the spec, in relay-v2.test.ts.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { HubKeyMismatchError, Initiator, MAX_FRAGMENT, MAX_FRAGMENT_V2, base64urlDecode, base64urlEncode } from "../src/pill_link/tunnel.js";
import type { Session } from "../src/pill_link/tunnel.js";
import { PILL } from "./hub.js";

interface Frame {
  kind: number;
  data: string;
  sealed: string;
}
const v = JSON.parse(readFileSync(resolve(PILL, "vendor/pill-link/web/test/vectors-v2.json"), "utf8")) as {
  hub_key: string;
  client_ephemeral_secret: string;
  max_fragment: number;
  fragment: number;
  hello: string;
  reply: string;
  session_id: string;
  client_to_hub: Frame[];
  hub_to_client: Frame[];
};
const b = base64urlDecode;

const initiator = () => Initiator.create(v.hub_key, b(v.client_ephemeral_secret), { maxFragment: v.max_fragment });

async function session(): Promise<Session> {
  return (await initiator()).finish(b(v.reply));
}

test("version 2: the handshake matches the Rust side byte for byte", async () => {
  assert.equal(v.max_fragment, MAX_FRAGMENT_V2);
  assert.ok(v.fragment > MAX_FRAGMENT && v.fragment < v.max_fragment, "the hub's choice is neither the offer nor version 1's");
  assert.equal(base64urlEncode((await initiator()).hello()), v.hello);
  const { version, fragment, sessionId } = await session();
  assert.equal(version, 2);
  assert.equal(fragment, v.fragment);
  assert.equal(base64urlEncode(sessionId), v.session_id);
});

test("version 2: frames sealed here are the Rust side's, and the hub's open", async () => {
  const { sealer, opener } = await session();
  // All asked for at once, as a tunnel does: each takes its nonce in order.
  const sealed = await Promise.all(v.client_to_hub.map((f) => sealer.sealAsync(f.kind, b(f.data))));
  assert.deepEqual(sealed.map(base64urlEncode), v.client_to_hub.map((f) => f.sealed));
  const opened = await Promise.all(v.hub_to_client.map((f) => opener.openAsync(b(f.sealed))));
  assert.deepEqual(
    opened.map((o) => ({ kind: o.kind, data: base64urlEncode(o.data) })),
    v.hub_to_client.map((f) => ({ kind: f.kind, data: f.data })),
  );
});

test("version 2: a changed choice of fragment or a changed frame is refused", async () => {
  const reply = b(v.reply);
  reply[40]! ^= 1;
  await assert.rejects((await initiator()).finish(reply), HubKeyMismatchError);
  const { opener } = await session();
  const frame = b(v.hub_to_client[0]!.sealed);
  frame[0]! ^= 1;
  await assert.rejects(opener.openAsync(frame), /failed authentication/);
});
