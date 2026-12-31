// A browser that keeps no token (`deviceAuth.ts`): the challenge its own key signs, the session's access token, the
// sealed token a hub from before either is told, each settled before the hello, and signed out only once nothing is left.

import "fake-indexeddb/auto";
import { afterEach, test } from "node:test";
import assert from "node:assert/strict";

import { WEB_TOKEN_HARDENING, askSession, dropKeys, dropKeysBut, newDeviceKey, openToken, originOf, proofMessage, readKeys, sealToken, writeKeys } from "../src/browserKeys.js";
import type { DeviceAuth, KeyRecord, SessionAnswer } from "../src/browserKeys.js";
import { Credentials, authOf } from "../src/deviceAuth.js";
import type { AuthReach } from "../src/deviceAuth.js";
import { VERSION } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import { directRoute } from "../src/routes.js";
import { until } from "./hub.js";
import { sleep } from "./util.js";

const DEVICE = "dev_01JD0000000000000000000016";
const HUB = "hpk_0123456789abcdef0123";
const FEED = "ws://127.0.0.1:9/";
const TOKEN = "the-devices-own-token";
type Said = { t: string; token?: string; proof?: { device: string; key: string; sig: string } } & Record<string, unknown>;

interface HubDoes {
  /** From before proofs: a first frame that is no hello is a goodbye. */
  old?: boolean;
  publicKey?: string;
  /** Tokens it takes, each once where it begins `pat_`. */
  tokens?: Set<string>;
  revoked?: boolean;
  /** The hub's key its welcomes say, and what else it offers. */
  hubKey?: string;
  features?: string[];
  /** Its welcomes wait for `hub.welcome()`. */
  hold?: boolean;
}

function fakeHub(does: HubDoes) {
  const hub = { said: [] as Said[], dials: 0, welcomes: 0, welcome: null as null | (() => void), open: null as null | { push(body: object): void; close(code: number, reason: string): void } };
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
    nonce = "";
    onopen: (() => void) | null = null;
    onmessage: ((event: { data: ArrayBuffer }) => void) | null = null;
    onclose: ((event: { code: number; reason: string }) => void) | null = null;
    onerror: (() => void) | null = null;
    constructor(public url: string) {
      hub.dials++;
      setTimeout(() => {
        this.readyState = 1;
        hub.open = { push: (body) => this.say(body), close: (code, reason) => this.close(code, reason) };
        this.onopen?.();
      }, 0);
    }
    say(body: object) {
      setTimeout(() => this.onmessage?.({ data: frame(body) }), 0);
    }
    bye(why: string, code: number) {
      this.say({ t: "bye", why, reason: why });
      setTimeout(() => this.close(code, why), 1);
    }
    send(data: Uint8Array) {
      const said = JSON.parse(new TextDecoder().decode(data.subarray(2))) as Said;
      hub.said.push(said);
      if (said.t === "device_prove") {
        if (does.old) return this.bye("hello", 1002);
        this.nonce = `nonce-${hub.dials}`;
        return this.say({ t: "device_challenge", nonce: this.nonce });
      }
      if (said.t === "hello") void this.hello(said);
    }
    async hello(said: Said) {
      let good = false;
      if (said.proof && does.publicKey) {
        const raw = (text: string) => Buffer.from(text, "base64url");
        const key = await crypto.subtle.importKey("raw", raw(does.publicKey), { name: "ECDSA", namedCurve: "P-256" }, true, ["verify"]);
        good = said.proof.device === DEVICE && (await crypto.subtle.verify({ name: "ECDSA", hash: "SHA-256" }, key, raw(said.proof.sig), proofMessage(HUB, DEVICE, this.nonce)));
      } else if (said.token && does.tokens?.has(said.token)) {
        good = true;
        if (said.token.startsWith("pat_")) does.tokens.delete(said.token);
      }
      if (!good || does.revoked) return this.bye("token", 4001);
      const welcome = () => {
        hub.welcomes++;
        this.say({ t: "welcome", member: "m", rev: 0, batch_ms: 10, screenful: 10, warm_most: 1, version: VERSION, features: ["feat:web_token_hardening", ...(does.features ?? [])], device: DEVICE, ...(does.hubKey ? { hub_key: does.hubKey } : {}) });
      };
      if (does.hold) hub.welcome = welcome;
      else welcome();
    }
    close(code = 1000, reason = "") {
      if (this.readyState === 3) return;
      this.readyState = 3;
      setTimeout(() => this.onclose?.({ code, reason }), 0);
    }
  }
  return { hub, does, socket: Socket as unknown as typeof WebSocket };
}

let next = 0;
/** A browser that holds a key and its token, sealed, as one that was moved off `localStorage` does. */
async function browser(more: Partial<DeviceAuth> = {}): Promise<{ auth: DeviceAuth; publicKey: string }> {
  const id = `browser-${++next}`;
  const { sign, publicKey } = await newDeviceKey();
  await writeKeys({ id, sign, ...(await sealToken(id, TOKEN)) });
  return { publicKey, auth: { v: 1, id, bind: "ab".repeat(32), device: DEVICE, key: { name: "k1", hub: HUB }, sealed: true, ...more } };
}

const asked: Array<{ url: string; bind: string | null }> = [];
const realFetch = globalThis.fetch;
/** The hub's `/session/token`, as `answers` says each time. */
function sessions(...answers: Array<{ status: number; token?: string; gone?: true } | "unreached">) {
  asked.length = 0;
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    const headers = new Headers(init.headers);
    asked.push({ url: String(url), bind: headers.get("x-pill-bind") });
    const now = answers.length > 1 ? answers.shift()! : answers[0]!;
    if (now === "unreached") throw new TypeError("failed to fetch");
    return new Response(JSON.stringify(now.token ? { token: now.token } : { error: "no", ...(now.gone ? { session: "gone" } : {}) }), { status: now.status });
  }) as typeof fetch;
}
afterEach(() => {
  globalThis.fetch = realFetch;
});

const start = (socket: typeof WebSocket, auth: DeviceAuth, more: object = {}) => startLocal({ url: FEED, token: "", auth, socket, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null, ...more });
const hellos = (hub: { said: Said[] }) => hub.said.filter((f) => f.t === "hello");

test("neither key can be taken out of the browser, and what is sealed opens for its own record alone", async () => {
  const { auth } = await browser();
  const kept = (await readKeys(auth.id)) as Required<KeyRecord>;
  await assert.rejects(crypto.subtle.exportKey("pkcs8", kept.sign));
  await assert.rejects(crypto.subtle.exportKey("raw", kept.seal));
  assert.equal(await openToken(kept), TOKEN);
  await assert.rejects(openToken({ ...kept, id: "another" }));
  assert.ok(!Buffer.from(kept.sealed).toString("latin1").includes(TOKEN));
});

test("a key signs each line's own challenge, and the token is never said", async () => {
  const { auth, publicKey } = await browser();
  const { hub, socket } = fakeHub({ publicKey });
  const { pill, close } = await start(socket, auth);
  try {
    await until(() => hub.welcomes === 1 && pill.status.line === "open", 5_000, "welcomed by its key");
    assert.deepEqual(hub.said.slice(0, 2).map((f) => f.t), ["device_prove", "hello"]);
    hub.open!.close(1006, "dropped");
    await until(() => hub.welcomes === 2, 5_000, "and again");
    const [first, second] = hellos(hub);
    assert.equal(first!.token, "");
    assert.notEqual(first!.proof!.sig, second!.proof!.sig);
    assert.ok(!JSON.stringify(hub.said).includes(TOKEN));
    assert.deepEqual(pill.status.authLost, []);
  } finally {
    await close();
  }
});

test("on the hub's own page the session is asked for a new access token for each line", async () => {
  const { auth } = await browser({ session: { origin: "http://127.0.0.1:9" } });
  const { hub, socket } = fakeHub({ tokens: new Set(["pat_1", "pat_2"]) });
  sessions({ status: 200, token: "pat_1" }, { status: 200, token: "pat_2" });
  const { close } = await start(socket, auth);
  try {
    await until(() => hub.welcomes === 1, 5_000, "welcomed by its session");
    hub.open!.close(1006, "dropped");
    await until(() => hub.welcomes === 2, 5_000, "and again");
    assert.deepEqual(hellos(hub).map((h) => h.token), ["pat_1", "pat_2"]);
    assert.deepEqual(asked[0], { url: "http://127.0.0.1:9/session/token", bind: auth.bind });
    assert.ok(!hub.said.some((f) => f.t === "device_prove"));
  } finally {
    await close();
  }
});

test("a hub from before proofs is told the sealed token, and the key is not taken for lost", async () => {
  const { auth } = await browser();
  const { hub, socket } = fakeHub({ old: true, tokens: new Set([TOKEN]) });
  const { pill, close } = await start(socket, auth);
  try {
    await until(() => hub.welcomes === 1 && pill.status.line === "open", 5_000, "welcomed by its token");
    assert.equal(hellos(hub).at(-1)!.token, TOKEN);
    assert.deepEqual(pill.status.authLost, []);
    assert.equal(pill.status.signedOut, undefined);
  } finally {
    await close();
  }
});

test("a hub rolled back to before all this signs out no browser that has only a session or a key: it is waited for", async () => {
  const { auth, publicKey } = await browser({ session: { origin: "http://127.0.0.1:9" } });
  const { sealed: _sealed, key: _key, ...session } = auth;
  const one = fakeHub({ tokens: new Set(["pat_back"]) });
  sessions({ status: 405 }, { status: 404 }, { status: 200, token: "pat_back" });
  const a = await start(one.socket, session);
  try {
    await until(() => one.hub.welcomes === 1, 5_000, "welcomed once the hub is the newer one again");
    assert.equal(hellos(one.hub).length, 1);
  } finally {
    await a.close();
  }
  const { session: _session, sealed: _s, ...key } = auth;
  const two = fakeHub({ old: true, publicKey });
  const b = await start(two.socket, key);
  try {
    await until(() => two.hub.dials >= 4, 5_000, "dialled again and again");
    two.does.old = false;
    await until(() => two.hub.welcomes === 1, 5_000, "welcomed by its key");
    assert.equal(b.pill.status.signedOut, undefined);
    assert.equal(hellos(two.hub).length, 1, "and never a hello that says nothing");
  } finally {
    await b.close();
  }
});

test("a session gone falls back to the key; one the hub forgot as it started again is asked for anew", async () => {
  const gone = await browser({ session: { origin: "http://127.0.0.1:9" } });
  const one = fakeHub({ publicKey: gone.publicKey });
  sessions({ status: 401, gone: true });
  const a = await start(one.socket, gone.auth);
  try {
    await until(() => one.hub.welcomes === 1 && a.pill.status.line === "open", 5_000, "welcomed by its key");
    assert.deepEqual(a.pill.status.authLost, ["session"]);
  } finally {
    await a.close();
  }
  // Only a session, as over plain http: the first access token is lost with the hub that gave it.
  const { auth } = await browser({ session: { origin: "http://127.0.0.1:9" } });
  const { key: _key, sealed: _sealed, ...alone } = auth;
  const two = fakeHub({ tokens: new Set(["pat_new"]) });
  sessions({ status: 200, token: "pat_lost" }, { status: 200, token: "pat_new" });
  const b = await start(two.socket, alone);
  try {
    await until(() => two.hub.welcomes === 1, 5_000, "welcomed by the second");
    assert.equal(b.pill.status.signedOut, undefined);
  } finally {
    await b.close();
  }
});

test("a hub not reached signs nobody out", async () => {
  const { auth } = await browser({ session: { origin: "http://127.0.0.1:9" } });
  const { key: _key, sealed: _sealed, ...alone } = auth;
  const { hub, socket } = fakeHub({ tokens: new Set(["pat_late"]) });
  sessions("unreached", { status: 503 }, { status: 200, token: "pat_late" });
  const { pill, close } = await start(socket, alone);
  try {
    await until(() => hub.welcomes === 1, 5_000, "welcomed once the session answers");
    assert.equal(hellos(hub).length, 1, "no hello said nothing meanwhile");
    assert.equal(pill.status.signedOut, undefined);
  } finally {
    await close();
  }
});

test("only the hub's own word that a session is gone is taken for it, and nothing a proxy answers in its place", async () => {
  const answered = async (status: number, body: string) => {
    globalThis.fetch = (async () => new Response(body, { status })) as typeof fetch;
    const said = await askSession("http://127.0.0.1:9", "token", "ab".repeat(32));
    assert.equal(said.ok, false);
    return !said.ok && said.gone;
  };
  const gone = JSON.stringify({ error: "no session of this page's", session: "gone" });
  assert.equal(await answered(401, gone), true);
  for (const status of [400, 403, 404, 405, 407, 408, 409, 421, 425, 429, 500, 502, 503]) assert.equal(await answered(status, gone), false, `${status}`);
  for (const body of ["", "<html>sign in to the network</html>", "null", '{"error":"no"}', '{"session":true}']) assert.equal(await answered(401, body), false, `a 401 of something else's: ${body}`);
  assert.equal(await answered(200, "{}"), false, "an answer with no token in it");

  // A browser that has only its session, as over plain http: waited for through all of them, and never signed out.
  const { auth } = await browser({ session: { origin: "http://127.0.0.1:9" } });
  const { key: _key, sealed: _sealed, ...alone } = auth;
  const { hub, socket } = fakeHub({ tokens: new Set(["pat_late"]) });
  sessions({ status: 429 }, { status: 403 }, { status: 408 }, { status: 401 }, { status: 200, token: "pat_late" });
  const { pill, close } = await start(socket, alone);
  try {
    await until(() => hub.welcomes === 1, 5_000, "welcomed once the session answers");
    assert.equal(hellos(hub).length, 1, "no hello said nothing meanwhile");
    assert.deepEqual([pill.status.signedOut, pill.status.authLost], [undefined, []]);
  } finally {
    await close();
  }
});

test("a key goes to the hub with the device's own token", async () => {
  const { auth, publicKey } = await browser();
  const { hub, socket } = fakeHub({ publicKey });
  const { pill, close } = await start(socket, auth);
  try {
    // Not `line`, open as the hello goes, nor `hub.welcomes`, counted as the welcome is sent: a key goes once it is read.
    await until(() => pill.hasFeature(WEB_TOKEN_HARDENING), 5_000, "welcomed");
    const kept = pill.addDeviceKey("a-public-key", TOKEN);
    await until(() => hub.said.some((f) => f.t === "device_key_add"), 5_000, "said");
    const { t: _t, ...said } = hub.said.find((f) => f.t === "device_key_add")!;
    assert.deepEqual(said, { public_key: "a-public-key", token: TOKEN });
    hub.open!.push({ t: "device_key_kept", key: "k2", hub_key: HUB });
    assert.deepEqual(await kept, { name: "k2", hub: HUB });
  } finally {
    await close();
  }
});

const PUSH = { provider: "apns" as const, device_token: "the-push-token", push_public_key: "the-push-key" };
/** What only the paired hub is to be told. */
const secrets = (hub: { said: Said[] }) => hub.said.filter((f) => f.t === "device_key_add" || f.t === "register_push" || connects(f));
/** A View's sign-in, connected: it carries the sign-in whole. */
const connects = (f: Said) => f.what === "sidebar_page_auth" && (f.action as { op?: string } | undefined)?.op === "connect";
const SIGN_IN = { kind: "api_key" as const, secret: "the-views-own-key" };
const WORKSPACE = { scope: "workspace" as const };

/** A browser welcomed by its hub, dialled again after a drop: its second hello is said, and the welcome held back. */
async function dialledAgain(does: HubDoes = {}) {
  const { auth, publicKey } = await browser();
  const made = fakeHub({ publicKey, hubKey: HUB, features: ["notifications_v1"], ...does });
  const { hub } = made;
  const local = await start(made.socket, auth);
  await until(() => local.pill.hasFeature(WEB_TOKEN_HARDENING), 5_000, "welcomed");
  made.does.hold = true;
  hub.open!.close(1006, "dropped");
  await until(() => hub.welcome !== null && local.engine.line.open, 5_000, "the second hello said");
  assert.ok(local.engine.features?.includes(WEB_TOKEN_HARDENING), "the last line's features are still there");
  return { ...made, ...local };
}

test("on a line dialled again the token and the push registration wait for the welcome of the same hub", async () => {
  const { hub, pill, close } = await dialledAgain();
  try {
    pill.registerPush(PUSH);
    assert.equal(await pill.addDeviceKey("a-public-key", TOKEN), null, "refused at once, to be tried again");
    await assert.rejects(pill.pageAuthConnect("github", SIGN_IN, WORKSPACE), /offline/);
    assert.deepEqual(secrets(hub), []);
    hub.welcome!();
    await until(() => hub.said.some((f) => f.t === "register_push"), 5_000, "the push registration said once it is welcomed");
    const kept = pill.addDeviceKey("a-public-key", TOKEN);
    await until(() => hub.said.some((f) => f.t === "device_key_add"), 5_000, "said");
    hub.open!.push({ t: "device_key_kept", key: "k2", hub_key: HUB });
    assert.deepEqual(await kept, { name: "k2", hub: HUB });
    const connected = pill.pageAuthConnect("github", SIGN_IN, WORKSPACE);
    await until(() => hub.said.some(connects), 5_000, "and the View's sign-in goes");
    const status = { connected: true, provider: "github", scope: "workspace", expired: false };
    hub.open!.push({ t: "sidebar_page_auth", req: hub.said.find(connects)!.req, status });
    assert.deepEqual(await connected, status);
    assert.deepEqual(secrets(hub).map((f) => f.t), ["register_push", "device_key_add", "get"], "once each");
  } finally {
    await close();
  }
});

test("another hub answering a line dialled again is told neither the token nor the push registration", async () => {
  const { hub, does, pill, close } = await dialledAgain();
  try {
    does.hubKey = "hpk_ffffffffffffffffffff";
    pill.registerPush(PUSH);
    assert.equal(await pill.addDeviceKey("a-public-key", TOKEN), null);
    await assert.rejects(pill.pageAuthConnect("github", SIGN_IN, WORKSPACE), /offline/);
    hub.welcome!();
    await until(() => !!pill.status.hubKeyChanged, 5_000, "told that it is another hub");
    assert.equal(pill.status.line, "stopped");
    assert.equal(await pill.addDeviceKey("a-public-key", TOKEN), null);
    await assert.rejects(pill.pageAuthConnect("github", SIGN_IN, WORKSPACE), /offline/);
    assert.deepEqual(secrets(hub), []);
    assert.ok(!JSON.stringify(hub.said).includes(TOKEN));
    assert.ok(!JSON.stringify(hub.said).includes(SIGN_IN.secret));
  } finally {
    await close();
  }
});

for (const how of ["moved to another way", "dropped and dialled again"] as const) {
  test(`a View's sign-in still waiting its turn through a relay is never said on the next line, ${how}`, async () => {
    const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
    // Only through a relay does a read wait its turn: three of 700 KiB, of which it holds one at a time.
    const relay = { relayUrl: "https://relay.example.com", hubKey: "A".repeat(43) };
    const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, relay, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
    const long = "c".repeat(700 * 1024);
    const failed = (asked: Promise<unknown>) => asked.then(() => "answered", (err: Error) => err.message);
    try {
      await until(() => engine.welcomes === 1, 5_000, "welcomed");
      const said = failed(pill.pageAuthConnect("said", { kind: "cookies", cookies: long }, WORKSPACE));
      const waits = failed(pill.pageAuthConnect("waits", { kind: "cookies", cookies: long }, WORKSPACE));
      const plain = failed(pill.pageAuthStatus(long, WORKSPACE));
      const waiting = () => (engine.stats() as unknown as { relay: { waiting: number } }).relay.waiting;
      await until(() => waiting() === 2, 5_000, "two wait their turn");
      assert.deepEqual(hub.said.filter(connects).map((f) => f.provider), ["said"]);
      const before = hub.said.length;
      does.hold = true;
      if (how === "moved to another way") {
        const ws = new socket("ws://127.0.0.1:10/");
        await until(() => ws.readyState === 1, 5_000, "the other way open");
        assert.equal(engine.line.swap(ws), true);
        assert.equal(await waits, "offline");
        await until(() => hub.said.slice(before).some((f) => f.what === "sidebar_page_auth"), 5_000, "a read with no secret goes with the hello, as ever");
      } else {
        hub.open!.close(1006, "dropped");
        assert.deepEqual(await Promise.all([said, waits, plain]), ["the line dropped", "the line dropped", "the line dropped"]);
      }
      await until(() => hub.welcome !== null, 5_000, "the next hello said");
      assert.equal(hub.said.slice(before).filter(connects).length, 0, "not before the welcome");
      hub.welcome!();
      await until(() => engine.welcomes === 2, 5_000, "welcomed again");
      await sleep(30);
      assert.equal(hub.said.slice(before).filter(connects).length, 0, "nor after it: it was refused");
    } finally {
      await close();
    }
  });
}

test("a line moved to another way without a drop holds them back again until that way's welcome", async () => {
  const { auth, publicKey } = await browser();
  const { hub, does, socket } = fakeHub({ publicKey, hubKey: HUB, features: ["notifications_v1"] });
  const { pill, engine, close } = await start(socket, auth);
  try {
    await until(() => pill.hasFeature(WEB_TOKEN_HARDENING), 5_000, "welcomed");
    // Another way to it, open, its device settled as `MultiLine` does before a line is moved.
    const ws = new socket("ws://127.0.0.1:10/");
    await until(() => ws.readyState === 1, 5_000, "the other way open");
    await new Credentials(auth).authorise(ws, ws.url);
    does.hold = true;
    assert.equal(engine.line.swap(ws), true);
    assert.equal(engine.line.state, "open", "open all along");
    pill.registerPush(PUSH);
    assert.equal(await pill.addDeviceKey("a-public-key", TOKEN), null);
    await assert.rejects(pill.pageAuthConnect("github", SIGN_IN, WORKSPACE), /offline/);
    await until(() => hub.welcome !== null, 5_000, "the hello said on it");
    assert.deepEqual(secrets(hub), []);
    hub.welcome!();
    await until(() => hub.said.some((f) => f.t === "register_push"), 5_000, "said once it is welcomed");
    const kept = pill.addDeviceKey("a-public-key", TOKEN);
    await until(() => hub.said.some((f) => f.t === "device_key_add"), 5_000, "and the key goes");
    hub.open!.push({ t: "device_key_kept", key: "k2", hub_key: HUB });
    assert.deepEqual(await kept, { name: "k2", hub: HUB });
  } finally {
    await close();
  }
});

test("records of keys no config names are let go of once they are old, and never one just written", async () => {
  const now = Date.now();
  await writeKeys({ id: "mine", at: 1 });
  await writeKeys({ id: "stray", at: now - 10 });
  await writeKeys({ id: "another-tabs-pairing" });
  await dropKeysBut({ id: "mine", device: "dev_1" }, now);
  assert.deepEqual([!!(await readKeys("mine")), !!(await readKeys("stray")), !!(await readKeys("another-tabs-pairing"))], [true, false, true]);
});

test("a newer key of the same device that the hub named is kept however old, and one it took the place of is not", async () => {
  const key = { name: "k", hub: "hpk_1" };
  await writeKeys({ id: "now", device: "dev_1", at: 5, key });
  await writeKeys({ id: "before", device: "dev_1", at: 4, key });
  await writeKeys({ id: "not-named", device: "dev_1", at: 6 });
  await writeKeys({ id: "next", device: "dev_1", at: 7, key });
  await writeKeys({ id: "anothers", device: "dev_2", at: 8, key });
  const left = async () => (await Promise.all(["now", "before", "not-named", "next", "anothers"].map(async (id) => ((await readKeys(id)) ? id : null)))).filter(Boolean);
  await dropKeysBut({ id: "now", device: "dev_1" }, Date.now());
  assert.deepEqual(await left(), ["now", "next"]);
  assert.equal((await readKeys("gone", "dev_1"))?.id, "next", "one that is gone is read as the device's newest");
  assert.equal(await readKeys("gone", "dev_2"), null);
  await dropKeysBut(null, Date.now());
  assert.deepEqual(await left(), []);
});

test("a key replaced by another tab is proved by the name it is kept with", async () => {
  const { auth, publicKey } = await browser();
  const record = (await readKeys(auth.id))!;
  await writeKeys({ ...record, device: auth.device, key: auth.key! });
  const { hub, socket } = fakeHub({ publicKey });
  const { pill, close } = await start(socket, { ...auth, id: "the-one-before", key: { name: "an-older-name", hub: auth.key!.hub } });
  try {
    await until(() => hub.welcomes === 1, 5_000, "welcomed");
    assert.deepEqual(hellos(hub).map((h) => h.proof?.key), [auth.key!.name]);
    assert.ok(!pill.status.signedOut);
  } finally {
    await close();
    await dropKeys(auth.id);
  }
});

test("a device signed out is refused every way it has, and then signed out", async () => {
  const { auth, publicKey } = await browser();
  const { hub, socket, does } = fakeHub({ publicKey, tokens: new Set([TOKEN]) });
  const { pill, close } = await start(socket, auth);
  try {
    await until(() => hub.welcomes === 1, 5_000, "welcomed");
    // On a line already welcomed the hub's word is final at once.
    does.revoked = true;
    hub.open!.push({ t: "bye", why: "token", reason: "this device's access was revoked" });
    await until(() => !!pill.status.signedOut, 5_000, "signed out");
    const dials = hub.dials;
    await sleep(100);
    assert.equal(hub.dials, dials, "and dials no more");
  } finally {
    await close();
  }
  const again = fakeHub({ publicKey, revoked: true });
  const b = await start(again.socket, auth);
  try {
    await until(() => !!b.pill.status.signedOut, 5_000, "signed out while it was away");
    assert.deepEqual(hellos(again.hub).map((h) => (h.proof ? "key" : h.token)), ["key", TOKEN]);
  } finally {
    await b.close();
  }
});

test("a browser whose keys are gone is signed out, not left dialling", async () => {
  const { hub, socket } = fakeHub({});
  const { pill, close } = await start(socket, { v: 1, id: "never-kept", bind: "00".repeat(32), device: DEVICE, key: { name: "k", hub: HUB }, sealed: true });
  try {
    await until(() => !!pill.status.signedOut, 5_000, "signed out");
    assert.equal(hellos(hub).length, 1);
  } finally {
    await close();
  }
});

test("a way added while the first dial is still going is settled too", async () => {
  const { auth, publicKey } = await browser();
  const { hub, socket } = fakeHub({ publicKey });
  const { pill, close } = await start(socket, auth);
  try {
    pill.setRoutes([directRoute("local", FEED), directRoute("local", "ws://127.0.0.1:10/")]);
    await until(() => hub.welcomes >= 1, 5_000, "welcomed");
    assert.ok(hellos(hub).every((h) => !!h.proof), "no hello said nothing");
    assert.equal(pill.status.signedOut, undefined);
  } finally {
    await close();
  }
});

test("ways are raced with the device settled on each before it wins", async () => {
  const { auth, publicKey } = await browser();
  const { hub, socket } = fakeHub({ publicKey });
  const { close } = await start(socket, auth, { routes: [directRoute("local", "ws://127.0.0.1:10/")], multi: { fetchJson: async () => ({ url: "/", hub_key: HUB }) } });
  try {
    await until(() => hub.welcomes >= 1, 5_000, "welcomed");
    assert.ok(hellos(hub).every((h) => !!h.proof));
  } finally {
    await close();
  }
});

test("the session goes first on its own hub's page, and the key first down any other way", async () => {
  const { auth } = await browser({ session: { origin: "https://hub.example.com" } });
  const order = async (url: string | null) => {
    const tried: string[] = [];
    const reach: AuthReach = {
      keys: async () => (tried.push("keys"), null),
      session: async (): Promise<SessionAnswer> => (tried.push("session"), { ok: false, gone: true }),
    };
    const ws = { readyState: 1 } as WebSocket;
    await new Credentials(auth, reach).authorise(ws, url);
    assert.deepEqual(authOf(ws), { by: null, token: "" });
    return tried;
  };
  assert.deepEqual(await order("wss://hub.example.com/"), ["session", "keys", "keys"]);
  assert.deepEqual(await order("ws://hub.example.com/"), ["keys", "session", "keys"], "another origin");
  assert.deepEqual(await order(null), ["keys", "session", "keys"], "through a relay");
  assert.equal(originOf("wss://hub.example.com/feed/"), "https://hub.example.com");
});
