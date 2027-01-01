// A browser that keeps no token (`deviceAuth.ts`): the challenge its own key signs, the session's access token, the
// sealed token a hub from before either is told, each settled before the hello, and signed out only once nothing is left.

import "fake-indexeddb/auto";
import { afterEach, test } from "node:test";
import assert from "node:assert/strict";

import { WEB_TOKEN_HARDENING, askSession, dropKeys, dropKeysBut, newDeviceKey, openToken, originOf, proofMessage, readKeys, sealToken, writeKeys } from "../src/browserKeys.js";
import type { DeviceAuth, KeyRecord, SessionAnswer } from "../src/browserKeys.js";
import { Credentials, authOf } from "../src/deviceAuth.js";
import type { AuthReach } from "../src/deviceAuth.js";
import { Pill } from "../src/client.js";
import type { Port } from "../src/client.js";
import { IdbDisk } from "../src/disk.js";
import type { HubKeys, Waiting } from "../src/disk.js";
import { TERMINAL_INPUT_ANOTHER_HUB } from "../src/index.js";
import { Engine } from "../src/engine.js";
import type { Locks } from "../src/engine.js";
import { VERSION } from "../src/frames.js";
import type { Cmd, Get } from "../src/frames.js";
import { startLocal } from "../src/local.js";
import type { ToPage, ToWorker } from "../src/protocol.js";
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
  e2eKey?: string;
  features?: string[];
  /** Its welcomes wait for `hub.welcome()`. */
  hold?: boolean;
  /** Ways that lead to another hub, by address: the key its welcomes say there. And those that do not open. */
  others?: Record<string, string>;
  shut?: Set<string>;
}

function fakeHub(does: HubDoes) {
  const hub = { said: [] as Said[], /** The address each was said to. */ to: [] as string[], dials: 0, welcomes: 0, welcome: null as null | (() => void), open: null as null | { push(body: object): void; /** Heard before this returns. */ now(body: object): void; close(code: number, reason: string): void } };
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
        if (does.shut?.has(url)) return this.close(1006, "shut");
        this.readyState = 1;
        hub.open = { push: (body) => this.say(body), now: (body) => this.onmessage?.({ data: frame(body) }), close: (code, reason) => this.close(code, reason) };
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
      hub.to.push(this.url);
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
        const hubKey = does.others?.[this.url] ?? does.hubKey;
        this.say({ t: "welcome", member: "m", rev: 0, batch_ms: 10, screenful: 10, warm_most: 1, version: VERSION, features: ["feat:web_token_hardening", ...(does.features ?? [])], device: DEVICE, ...(hubKey ? { hub_key: hubKey } : {}), ...(does.e2eKey ? { hub_e2e_key: does.e2eKey } : {}) });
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

// ------------------------------------------- what carries a secret waits for the welcome, and is not lost to it

const S = "never-before-the-welcome";
const OTHER_HUB = "hpk_ffffffffffffffffffff";
const TERM = { node: "nod_01JD0000000000000000000016", terminalId: "pty-1" };
/** Commands and reads as said, in order: a command and a `read` by name, any other read by what it asks. */
const asks = (hub: { said: Said[] }, from = 0) =>
  hub.said.slice(from).flatMap((f) => (f.t === "cmd" ? [String(f.name)] : f.t === "get" ? [String(f.what === "read" ? f.name : f.what)] : []));
/** How a command or a read ended: its answer, or the words it failed with. */
const ended = <T>(asked: Promise<T>) => asked.then((v) => v as unknown, (err: Error) => err.message);
const keys = (pill: Pill) => (n: number, terminalId = TERM.terminalId) => ended(pill.terminalInput({ node: TERM.node, terminalId, viewerId: "v", seq: n, dataB64: btoa(`${S} ${n}`) }));
/** The hub answers all it was asked from `from` on that is not answered yet. */
function answerer(hub: ReturnType<typeof fakeHub>["hub"]) {
  const answered = new Set<Said>();
  return (from = 0) => {
    for (const f of hub.said.slice(from)) {
      if (answered.has(f)) continue;
      answered.add(f);
      if (f.t === "cmd") hub.open!.push({ t: "done", id: f.id, rev: 0, output: {} });
      else if (f.t === "get" && f.what === "read") hub.open!.push({ t: "read_got", req: f.req, answer: { read: f.name } });
      else if (f.t === "get" && f.what === "terminal_subscribe") hub.open!.push({ t: "terminal_subscribed", req: f.req, session: { node: f.node, id: f.terminal_id } });
      else if (f.t === "get" && String(f.what).startsWith("terminal_")) hub.open!.push({ t: "terminal_ack", req: f.req });
    }
  };
}
const isOk = (a: unknown) => (a as { ok?: boolean }).ok === true;
const whyNot = (a: unknown) => (a as { rejected?: { why?: string } }).rejected?.why;

test("on a line dialled again what carries a secret waits for the welcome, then goes once, in order", async () => {
  const { hub, pill, close } = await dialledAgain();
  const answer = answerer(hub);
  try {
    const from = hub.said.length;
    const sent = [
      pill.send("wiki.write", { slug: "first", body: "b" }),
      pill.send("vault.settings_unlock", { password: S }),
      pill.send("account.add", { name: "OpenAI", kind: "key", key: S }),
      pill.send("routine.create", { steps: [{ headers: { "X-Key": S } }] }),
      pill.send("integration.owner_step", { integration_id: "openbao", step: "probe", verify_token: S }),
      pill.send("integration.extension_pair", { integration: "your-browser", step: "start", host_proof: S }),
      pill.send("wiki.write", { slug: "last", body: "b" }),
    ].map((one) => ended(one.answer));
    const reads = [ended(pill.read("secrets.list", { settings_token: S })), ended(pill.read("secret.history", { name: "a" })), ended(pill.read("wiki.list", {}))];
    const watched = ended(pill.terminalSubscribe(TERM));
    const typed = [keys(pill)(1), keys(pill)(1, "pty-2"), keys(pill)(2, "pty-2")];
    await until(() => asks(hub, from).includes("wiki.list"), 5_000, "what carries none goes at once");
    await sleep(50);
    assert.deepEqual(asks(hub, from), ["wiki.write", "wiki.list"], "and nothing else before the welcome");
    assert.ok(!JSON.stringify(hub.said).includes(S));
    hub.welcome!();
    await until(() => asks(hub, from).length >= 13, 5_000, "all of it goes once welcomed");
    assert.deepEqual(asks(hub, from), [
      "wiki.write", "wiki.list",
      "vault.settings_unlock", "account.add", "routine.create", "integration.owner_step", "integration.extension_pair", "wiki.write",
      "secrets.list", "secret.history", "terminal_subscribe", "terminal_input", "terminal_input",
    ]);
    answer(from);
    await until(() => asks(hub, from).length === 14, 5_000, "and what was typed, once its terminal is watched");
    answer(from);
    assert.ok((await Promise.all(sent)).every(isOk));
    assert.deepEqual(await Promise.all(reads), [{ read: "secrets.list" }, { read: "secret.history" }, { read: "wiki.list" }]);
    assert.deepEqual(await watched, { node: TERM.node, id: "pty-1" });
    assert.deepEqual(await Promise.all(typed), [undefined, undefined, undefined]);
    await sleep(30);
    assert.equal(asks(hub, from).length, 14, "each once");
  } finally {
    await close();
  }
});

test("commands made with no line go in the order made: one after a secret does not pass it before the welcome", async () => {
  const { hub, does, pill, engine, close } = await dialledAgain();
  try {
    hub.welcome!();
    await until(() => engine.welcomes === 2, 5_000, "welcomed again");
    does.shut = new Set([FEED]);
    hub.open!.close(1006, "dropped");
    await until(() => pill.status.line !== "open", 5_000, "no line");
    const from = hub.said.length;
    const sent = [["wiki.write", { slug: "first" }], ["vault.settings_unlock", { password: S }], ["wiki.write", { slug: "last" }]] as const;
    const answers = sent.map(([name, args]) => ended(pill.send(name, args).answer));
    assert.equal(await ended(pill.read("secrets.list", { settings_token: S })), "offline", "a read with no line is refused, as ever");
    hub.welcome = null;
    does.shut.clear();
    await until(() => hub.welcome !== null, 5_000, "the next hello said");
    await sleep(30);
    const slugs = () => hub.said.slice(from).filter((f) => f.t === "cmd").map((f) => (f.args as { slug?: string }).slug ?? f.name);
    assert.deepEqual(slugs(), ["first"]);
    hub.welcome!();
    await until(() => slugs().length === 3, 5_000, "the rest go");
    assert.deepEqual(slugs(), ["first", "vault.settings_unlock", "last"]);
    answerer(hub)(from);
    assert.ok((await Promise.all(answers)).every(isOk));
  } finally {
    await close();
  }
});

for (const [ways, more] of [["the one way known", {}], ["the paired way of several", { routes: [] }]] as Array<[string, object]>) {
  test(`another hub answering on ${ways} is told no secret, and neither is it once trusted`, async () => {
    const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
    const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null, ...more });
    try {
      await until(() => engine.welcomes === 1, 5_000, "welcomed");
      Object.assign(does, { hold: true, hubKey: OTHER_HUB });
      hub.open!.close(1006, "dropped");
      await until(() => hub.welcome !== null && engine.line.open, 5_000, "the second hello said");
      const from = hub.said.length;
      const secret = ended(pill.send("vault.settings_unlock", { password: S }).answer);
      const plain = ended(pill.send("wiki.write", { slug: "kept" }).answer);
      const list = ended(pill.read("secrets.list", { settings_token: S }));
      const typed = keys(pill)(1);
      await sleep(30);
      hub.welcome!();
      assert.equal(whyNot(await secret), "hub_key_changed", "answered, not left waiting");
      assert.deepEqual([await list, await typed], ["the line dropped", "the line dropped"]);
      await until(() => !!pill.status.hubKeyChanged && pill.status.line === "stopped", 5_000, "stopped");
      assert.equal(whyNot(await ended(pill.send("account.add", { kind: "key", key: S }).answer)), "hub_key_changed", "a new one at once");
      assert.deepEqual(asks(hub, from), []);
      does.hold = false;
      pill.trustHubKey();
      await until(() => asks(hub, from).length > 0, 5_000, "what carries no secret goes to the hub trusted");
      answerer(hub)(from);
      assert.ok(isOk(await plain));
      await sleep(30);
      assert.deepEqual(asks(hub, from), ["wiki.write"]);
      assert.ok(!JSON.stringify(hub.said).includes(S));
      const again = ended(pill.send("vault.settings_unlock", { password: "for-the-new-hub" }).answer);
      await until(() => asks(hub, from).length === 2, 5_000, "one made for it goes");
      answerer(hub)(from + 1);
      assert.ok(isOk(await again));
    } finally {
      await close();
    }
  });
}

/** A command as a page left it on the device: one that carries `key`, a secret no list names, or none. */
const left = (n: number, slug: string, madeFor: HubKeys | null, key?: string, made = Date.now()): Waiting => ({
  n, id: `left-${slug}`, name: key ? "routine.create" : "wiki.write", args: key ? { slug, steps: [{ headers: { "X-Key": key } }] } : { slug }, made, ...(madeFor ? { madeFor } : {}),
});
const slugsOf = (hub: { said: Said[] }, from = 0) => hub.said.slice(from).filter((f) => f.t === "cmd").map((f) => (f.args as { slug: string }).slug);
const FIRST_HUB: HubKeys = { hub: HUB, e2e: null };
const TRUSTED: HubKeys = { hub: OTHER_HUB, e2e: null };
const HOUR = 3_600_000;
/** Another tab writes until `gone`. */
function otherTab() {
  const tab = { gone: () => {} };
  const locks: Locks = {
    async request(_name, options, fn) {
      if (options.ifAvailable) return fn(null);
      await new Promise<void>((resolve) => (tab.gone = resolve));
      return fn({});
    },
  };
  return { tab, locks };
}

for (const trusted of ["after", "before"] as const) {
  test(`a secret another tab left for the hub paired with is not taken for the one trusted ${trusted} this tab writes`, async () => {
    const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
    const name = `left-by-a-tab-${trusted}`;
    const { tab, locks } = otherTab();
    const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, locks, disk: new IdbDisk(name), waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
    const disk = new IdbDisk(name);
    const refused: string[] = [];
    pill.onRefused((a) => refused.push(`${a.id} ${whyNot(a)}`));
    try {
      await until(() => engine.welcomes === 1, 5_000, "welcomed");
      does.hubKey = OTHER_HUB;
      hub.open!.close(1006, "dropped");
      await until(() => !!pill.status.hubKeyChanged && pill.status.line === "stopped", 5_000, "stopped");
      const from = hub.said.length;
      const slugs = () => slugsOf(hub, from);
      // The clock was set back since: made for the first hub, later than anything here.
      const outbox = [left(1, "secret", FIRST_HUB, S, Date.now() + HOUR), left(2, "plain", FIRST_HUB), left(4, "unnamed", null, S)];
      if (trusted === "before") {
        pill.trustHubKey();
        await until(() => engine.welcomes === 2, 5_000, "welcomed by the hub trusted");
        // The other tab trusted it too, and was asked for this since.
        outbox.push(left(3, "since", TRUSTED, "for-the-new-hub", Date.now() - HOUR));
      }
      await disk.replaceOutbox(outbox);
      tab.gone();
      await until(() => refused.length > 1, 5_000, "the secrets are refused as they are read");
      if (trusted === "after") pill.trustHubKey();
      const goes = trusted === "after" ? ["plain"] : ["plain", "since"];
      await until(() => slugs().length >= goes.length, 5_000, "what is not the first hub's alone goes");
      await sleep(30);
      assert.deepEqual(slugs(), goes);
      assert.ok(!JSON.stringify(hub.said).includes(S));
      assert.deepEqual(refused, ["left-secret hub_key_changed", "left-unnamed hub_key_changed"], "each said once");
      assert.ok(!JSON.stringify(await disk.loadOutbox()).includes(S), "nor is it left on the device");
    } finally {
      await close();
      await disk.close();
    }
  });
}

test("a secret refused while the outbox is being written is taken off the device, and a relaunch never sends it", async () => {
  const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: OTHER_HUB, hold: true });
  const name = "refused-while-written";
  const disk = new IdbDisk(name);
  await disk.replaceOutbox([left(1, "secret", FIRST_HUB, S), left(2, "plain", FIRST_HUB)]);
  let write: null | (() => void) = null;
  /** Its launch read fails, so the outbox is read by itself, and written afresh once `write` says so. */
  class Slow extends IdbDisk {
    override async loadFirst(): Promise<never> {
      throw new Error("not read");
    }
    override async replaceOutbox(commands: Waiting[]) {
      await new Promise<void>((resolve) => (write = resolve));
      return super.replaceOutbox(commands);
    }
  }
  const more = { locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null };
  const first = await startLocal({ url: FEED, token: TOKEN, socket, hubKey: HUB, disk: new Slow(name), ...more });
  const refused: string[] = [];
  first.pill.onRefused((a) => refused.push(`${a.id} ${whyNot(a)}`));
  try {
    await until(() => write !== null && hub.welcome !== null, 5_000, "being written, and the hello said");
    hub.welcome!();
    await until(() => refused.length > 0 && first.pill.status.line === "stopped", 5_000, "refused as the key changed");
    write!();
    const kept = async () => (await disk.loadOutbox()).map((c) => c.id);
    for (let i = 0; i < 100 && (await kept()).length !== 1; i++) await sleep(10);
    assert.deepEqual(await kept(), ["left-plain"], "what was refused did not stay with what was written");
    assert.deepEqual(refused, ["left-secret hub_key_changed"]);
  } finally {
    await first.close();
  }
  does.hold = false;
  const from = hub.said.length;
  const again = await startLocal({ url: FEED, token: TOKEN, socket, hubKey: OTHER_HUB, disk: new IdbDisk(name), ...more });
  try {
    await until(() => slugsOf(hub, from).length > 0, 5_000, "what carries no secret goes to the hub trusted");
    await sleep(30);
    assert.deepEqual(slugsOf(hub, from), ["plain"]);
    assert.ok(!JSON.stringify(hub.said).includes(S));
  } finally {
    await again.close();
    disk.close();
  }
});

for (const when of ["while", "just as"] as const) test(`a command answered ${when} the outbox another tab left is read is not taken from it and sent again`, async () => {
  const { hub, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
  const name = `answered-${when}-read`;
  const disk = new IdbDisk(name);
  await disk.replaceOutbox([left(1, "one", FIRST_HUB)]);
  let read: null | (() => void) = null;
  class Slow extends IdbDisk {
    // The very promise the engine waits on, so what waits on it goes on ahead of anything asked for after `read`.
    override loadOutbox() {
      return new Promise<Waiting[]>((resolve) => void super.loadOutbox().then((got) => (read = () => resolve(got))));
    }
  }
  const { tab, locks } = otherTab();
  const { pill, close } = await startLocal({ url: FEED, token: TOKEN, socket, hubKey: HUB, locks, disk: new Slow(name), waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
  try {
    await until(() => slugsOf(hub).length === 1 && hub.welcomes === 1, 5_000, "sent from this tab");
    tab.gone();
    await until(() => read !== null, 5_000, "the outbox being read");
    if (when === "while") {
      answerer(hub)();
      await until(() => pill.status.waiting === 0, 5_000, "answered");
      read!();
    } else {
      read!();
      hub.open!.now({ t: "done", id: "left-one", rev: 0, output: {} });
    }
    for (let i = 0; i < 100 && (await disk.loadOutbox()).length; i++) await sleep(10);
    await sleep(30);
    assert.deepEqual([slugsOf(hub), await disk.loadOutbox()], [["one"], []]);
  } finally {
    await close();
    disk.close();
  }
});

test("a secret refused as the outbox is read is refused once, though the outbox could not be written and is read again", async () => {
  const { hub, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: OTHER_HUB });
  const name = "refused-once";
  const disk = new IdbDisk(name);
  await disk.replaceOutbox([left(1, "secret", FIRST_HUB, S), left(2, "plain", FIRST_HUB)]);
  let writes = 0;
  class Failing extends IdbDisk {
    override async loadFirst(): Promise<never> {
      throw new Error("not read");
    }
    override async replaceOutbox(commands: Waiting[]) {
      if (++writes === 1) throw new Error("not written");
      return super.replaceOutbox(commands);
    }
  }
  const { pill, close } = await startLocal({ url: FEED, token: TOKEN, socket, hubKey: OTHER_HUB, locks: null, disk: new Failing(name), saveRetryEvery: 50, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
  const refused: string[] = [];
  pill.onRefused((a) => refused.push(`${a.id} ${whyNot(a)}`));
  try {
    await until(() => writes > 1 && slugsOf(hub).length > 0, 5_000, "written the second time");
    for (let i = 0; i < 100 && (await disk.loadOutbox()).length !== 1; i++) await sleep(10);
    await sleep(30);
    assert.deepEqual([refused, slugsOf(hub), (await disk.loadOutbox()).map((c) => c.id)], [["left-secret hub_key_changed"], ["plain"], ["left-plain"]]);
  } finally {
    await close();
    disk.close();
  }
});

const E2E = "A".repeat(43);
const OTHER_E2E = "B".repeat(42) + "A";
/** What a page left, and what a launch with these keys pinned sends of it (`sent`, in order) and refuses. */
const RELAUNCHES: Array<{ of: string; pinned: { hubKey?: string; e2eKey?: string }; /** What the hub's welcomes say, `OTHER_HUB` alone when left out. */ says?: { hubKey?: string; e2eKey?: string }; outbox: Waiting[]; sent: string[]; refused: string[] }> = [
  {
    of: "with the key trusted pinned, whatever the clock said",
    pinned: { hubKey: OTHER_HUB },
    outbox: [left(1, "old", FIRST_HUB, S, Date.now() + HOUR), left(2, "unnamed", null, S), left(3, "plain", FIRST_HUB), left(4, "plain-unnamed", null), left(5, "new", TRUSTED, "for-the-new-hub", 1)],
    sent: ["plain", "plain-unnamed", "new"],
    refused: ["left-old", "left-unnamed"],
  },
  {
    of: "with the same key pinned, and another one end to end",
    pinned: { hubKey: OTHER_HUB, e2eKey: OTHER_E2E },
    outbox: [left(1, "old", { hub: OTHER_HUB, e2e: E2E }, S), left(2, "before-any", TRUSTED, S), left(3, "new", { hub: OTHER_HUB, e2e: OTHER_E2E }, "for-the-new-hub")],
    sent: ["new"],
    refused: ["left-old", "left-before-any"],
  },
  {
    of: "with no key pinned, once a welcome says one",
    pinned: {},
    outbox: [left(1, "old", FIRST_HUB, S), left(2, "before-any", { hub: null, e2e: null }, "for-the-first-hub-met"), left(3, "new", TRUSTED, "for-the-new-hub"), left(4, "unnamed", null, S), left(5, "half", { hub: null, e2e: E2E }, S), left(6, "plain-unnamed", null)],
    sent: ["before-any", "new", "plain-unnamed"],
    refused: ["left-old", "left-unnamed", "left-half"],
  },
  {
    of: "with no key pinned, once a welcome says the one end to end alone",
    pinned: {},
    says: { e2eKey: OTHER_E2E },
    outbox: [left(1, "half", FIRST_HUB, S), left(2, "unnamed", null, S), left(3, "new", { hub: null, e2e: OTHER_E2E }, "for-the-new-hub")],
    sent: ["new"],
    refused: ["left-half", "left-unnamed"],
  },
  {
    of: "with no key pinned, once a welcome says both, one of them named",
    pinned: {},
    says: { hubKey: HUB, e2eKey: E2E },
    outbox: [left(1, "half", FIRST_HUB, "for-the-first-hub"), left(2, "other-half", { hub: null, e2e: E2E }, "for-the-first-hub"), left(3, "neither", { hub: null, e2e: OTHER_E2E }, S), left(4, "one-of-two", { hub: OTHER_HUB, e2e: E2E }, S)],
    sent: ["half", "other-half"],
    refused: ["left-neither", "left-one-of-two"],
  },
  {
    of: "with what names its hub in no shape known",
    pinned: {},
    outbox: [OTHER_HUB, [OTHER_HUB], {}, { hub: null }, { hub: null, e2e: 5 }].map((madeFor, i) => left(i + 1, `odd-${i}`, madeFor as unknown as HubKeys, S)),
    sent: [],
    refused: [0, 1, 2, 3, 4].map((i) => `left-odd-${i}`),
  },
];
for (const [i, { of, pinned, says, outbox, sent, refused }] of RELAUNCHES.entries()) {
  test(`a relaunch sends no secret the last page left for another hub: ${of}`, async () => {
    const { hub, socket } = fakeHub({ tokens: new Set([TOKEN]), ...(says ?? { hubKey: OTHER_HUB }) });
    const name = `relaunched-${i}`;
    const disk = new IdbDisk(name);
    await disk.replaceOutbox(outbox);
    const posted: ToPage[] = [];
    const engine = new Engine({ url: FEED, token: TOKEN, socket, ...pinned, locks: null, disk: new IdbDisk(name), waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null, post: (m) => void posted.push(m) });
    try {
      await engine.start();
      await until(() => hub.welcomes === 1 && slugsOf(hub).length >= sent.length, 5_000, "what is for this hub goes");
      await sleep(30);
      assert.deepEqual(slugsOf(hub), sent);
      assert.ok(!JSON.stringify(hub.said).includes(S));
      const answers = posted.flatMap((m, at) => (m.op === "answer" ? [{ at, id: m.answer.id, why: whyNot(m.answer) }] : []));
      assert.deepEqual(answers.map((a) => `${a.id} ${a.why}`), refused.map((id) => `${id} hub_key_changed`), "each said once");
      const ready = posted.findIndex((m) => m.op === "status" && m.status.ready);
      assert.ok(ready >= 0 && answers.every((a) => a.at > ready), "and only once the page can hear it");
      const kept = (await disk.loadOutbox()).map((c) => c.id);
      assert.deepEqual(kept, outbox.map((c) => c.id).filter((id) => !refused.includes(id)), "nor is it left on the device");
    } finally {
      engine.stop();
      await engine.saveNow();
      disk.close();
    }
  });
}

test("what is kept on the device names the hub it was made for, and goes to it after a relaunch", async () => {
  const { hub, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
  const name = "names-its-hub";
  const disk = new IdbDisk(name);
  const more = { url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null };
  const steps = (key: string) => ({ slug: key, steps: [{ headers: { "X-Key": key } }] });
  const first = await startLocal({ ...more, disk: new IdbDisk(name) });
  try {
    await until(() => first.engine.welcomes === 1, 5_000, "welcomed");
    void ended(first.pill.send("routine.create", steps("mine")).answer);
    await until(() => slugsOf(hub).length === 1, 5_000, "sent, and never answered");
    for (let i = 0; i < 100 && !(await disk.loadOutbox()).length; i++) await sleep(10);
    assert.deepEqual((await disk.loadOutbox()).map((c) => c.madeFor), [FIRST_HUB]);
  } finally {
    await first.close();
  }
  const again = await startLocal({ ...more, hubKey: HUB, disk: new IdbDisk(name) });
  try {
    await until(() => slugsOf(hub).length === 2, 5_000, "sent again to the same hub");
    answerer(hub)();
    await until(() => again.pill.status.waiting === 0, 5_000, "answered");
  } finally {
    await again.close();
    disk.close();
  }
});

for (const when of ["at rest", "being written afresh"] as const) {
  test(`what was made before the hub was known names it on the device once it is, the outbox ${when}, so a relaunch still sends it`, async () => {
    const { hub, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB, e2eKey: E2E, hold: true });
    const name = `named-once-known-${when}`;
    const disk = new IdbDisk(name);
    await disk.replaceOutbox([left(1, "none", { hub: null, e2e: null }, "mine"), left(2, "half", FIRST_HUB, "mine-too"), left(3, "unnamed", null)]);
    let write = null as null | (() => void);
    class Slow extends IdbDisk {
      override async loadFirst(): Promise<never> {
        throw new Error("not read");
      }
      override async replaceOutbox(commands: Waiting[]) {
        await new Promise<void>((resolve) => (write = resolve));
        return super.replaceOutbox(commands);
      }
    }
    const more = { url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null };
    const first = await startLocal({ ...more, disk: when === "at rest" ? new IdbDisk(name) : new Slow(name) });
    const kept = async () => (await disk.loadOutbox()).map((c) => c.madeFor);
    const both: HubKeys = { hub: HUB, e2e: E2E };
    try {
      await until(() => hub.welcome !== null && (when === "at rest" || write !== null), 5_000, "the hello said");
      hub.welcome!();
      await until(() => slugsOf(hub).length === 3, 5_000, "sent, and never answered");
      write?.();
      for (let i = 0; i < 100 && !(await kept())[1]?.e2e; i++) await sleep(10);
      assert.deepEqual(await kept(), [both, both, undefined], "and what said nothing of its hub still says nothing");
    } finally {
      // As a page that goes: nothing is written as it does.
      first.engine.stop();
      await first.close();
    }
    const from = hub.said.length;
    hub.welcome = null;
    const again = await startLocal({ ...more, hubKey: HUB, e2eKey: E2E, disk: new IdbDisk(name) });
    try {
      await until(() => hub.welcome !== null, 5_000, "the second hello said");
      hub.welcome!();
      await until(() => slugsOf(hub, from).length === 3, 5_000, "sent again to the same hub");
      assert.deepEqual([...slugsOf(hub, from)].sort(), ["half", "none", "unnamed"]);
    } finally {
      await again.close();
      disk.close();
    }
  });
}

for (const [ways, more] of [["the one way known", {}], ["the paired way of several", { routes: [] }]] as Array<[string, object]>) {
  test(`what was typed into a watched terminal is not kept for a hub trusted since, on ${ways}`, async () => {
    const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
    const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null, ...more });
    const answer = answerer(hub);
    try {
      await until(() => engine.welcomes === 1, 5_000, "welcomed");
      const watched = pill.terminalSubscribe(TERM);
      await until(() => asks(hub).length === 1, 5_000, "asked");
      answer();
      await watched;
      const flown = keys(pill)(1);
      await until(() => asks(hub).length === 2, 5_000, "typed to the hub paired with, its answer lost");
      Object.assign(does, { hold: true, hubKey: OTHER_HUB });
      hub.open!.close(1006, "dropped");
      await until(() => hub.welcome !== null && pill.status.line === "open", 5_000, "the second hello said");
      const from = hub.said.length;
      const held = keys(pill)(2);
      const told: string[] = [];
      pill.onTerminalEvent((e) => told.push(e.event.kind));
      await sleep(30);
      hub.welcome!();
      assert.deepEqual(await Promise.all([flown, held]), [TERMINAL_INPUT_ANOTHER_HUB, TERMINAL_INPUT_ANOTHER_HUB], "answered, not left waiting");
      await until(() => !!pill.status.hubKeyChanged && pill.status.line === "stopped", 5_000, "stopped");
      const asking = pill as unknown as { request(message: object): Promise<unknown> };
      const request = asking.request;
      let asked = 0;
      asking.request = function (message) {
        asked++;
        return request.call(this, message);
      };
      assert.deepEqual([await keys(pill)(3), await keys(pill)(1, "pty-unwatched")], [TERMINAL_INPUT_ANOTHER_HUB, TERMINAL_INPUT_ANOTHER_HUB], "and what is typed meanwhile, watched or not");
      assert.equal(asked, 0, "at once, the engine not asked");
      asking.request = request;
      // Longer than the first wait before a terminal is asked for again.
      await sleep(600);
      assert.ok(!told.includes("resubscribing"), `not asked for while the person decides: ${told}`);
      does.hold = false;
      pill.trustHubKey();
      await until(() => asks(hub, from).includes("terminal_subscribe"), 5_000, "watched again on the hub trusted");
      answer(from);
      await sleep(50);
      assert.deepEqual(asks(hub, from), ["terminal_subscribe"], "which is typed nothing from before");
      const fresh = keys(pill)(4);
      await until(() => asks(hub, from).length === 2, 5_000, "what is typed since goes");
      answer(from);
      assert.equal(await fresh, undefined);
      assert.deepEqual(hub.said.slice(from).filter((f) => f.what === "terminal_input").map((f) => f.seq), [4]);
    } finally {
      await close();
    }
  });
}

for (const [ways, more] of [["the one way known", {}], ["the paired way of several", { routes: [] }]] as Array<[string, object]>) {
  test(`what was typed on a page not told yet that another hub answered is not kept for that hub, on ${ways}`, async () => {
    const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
    // What the engine says waits while the page is busy (`stalled`), and comes one by one once it is not.
    const said: ToPage[] = [];
    let stalled = false;
    let line = "";
    let page: (event: MessageEvent) => void = () => {};
    const port: Port = { postMessage: (m) => engine.handle(m as ToWorker), addEventListener: (_type, listener) => void (page = listener) };
    const hear = () => {
      const data = stalled ? undefined : said.shift();
      if (data) page({ data } as MessageEvent);
    };
    const engine: Engine = new Engine({
      url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null, ...more,
      post: (m) => {
        if (m.op === "status") line = m.status.line;
        said.push(m);
        setImmediate(hear);
      },
    });
    const pill = new Pill(port);
    const answer = answerer(hub);
    try {
      await engine.start();
      await until(() => engine.welcomes === 1, 5_000, "welcomed");
      const watched = pill.terminalSubscribe(TERM);
      await until(() => asks(hub).length === 1, 5_000, "asked");
      answer();
      await watched;
      stalled = true;
      does.hubKey = OTHER_HUB;
      hub.open!.close(1006, "dropped");
      await until(() => hub.welcomes === 2 && line === "stopped", 5_000, "another hub answered, and the line stopped");
      assert.equal(pill.status.hubKeyChanged, undefined, "which the page has not heard");
      const typed = keys(pill)(1);
      stalled = false;
      for (; said.length; await sleep(0)) hear();
      const from = hub.said.length;
      pill.trustHubKey();
      await until(() => asks(hub, from).includes("terminal_subscribe"), 5_000, "watched again on the hub trusted");
      answer(from);
      await sleep(50);
      assert.deepEqual(asks(hub, from), ["terminal_subscribe"], "which is typed nothing from before");
      assert.equal(await typed, TERMINAL_INPUT_ANOTHER_HUB);
    } finally {
      engine.stop();
      await engine.saveNow();
    }
  });
}

test("a secret waits past a way that leads to another hub, and goes on the way that leads to this one", async () => {
  const wrong = "ws://127.0.0.1:10/";
  const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB, others: { [wrong]: OTHER_HUB }, shut: new Set([FEED]), hold: true });
  const { pill, engine, close } = await startLocal({
    url: FEED, token: TOKEN, hubKey: HUB, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null,
    routes: [directRoute("local", wrong)], multi: { fetchJson: async () => ({ url: "/", hub_key: HUB }) },
  });
  try {
    await until(() => hub.welcome !== null && engine.line.open, 5_000, "the hello said the wrong way");
    const secret = ended(pill.send("vault.settings_unlock", { password: S }).answer);
    await sleep(30);
    Object.assign(does, { hold: false, shut: new Set() });
    hub.welcome!();
    await until(() => asks(hub).length > 0, 5_000, "the command goes");
    assert.deepEqual(hub.said.flatMap((f, i) => (f.t === "cmd" ? [hub.to[i]] : [])), [FEED]);
    assert.ok(hub.to.includes(wrong), "the wrong way was tried");
    assert.equal(engine.hubKeyChanged, null);
    answerer(hub)();
    assert.ok(isOk(await secret));
  } finally {
    await close();
  }
});

test("a line moved to another way holds back again a secret said on the last one, and goes round no loop", async () => {
  const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
  const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
  const answer = answerer(hub);
  try {
    await until(() => engine.welcomes === 1, 5_000, "welcomed");
    const watched = pill.terminalSubscribe(TERM);
    await until(() => asks(hub).length === 1, 5_000, "watched");
    answer();
    await watched;
    const secret = ended(pill.send("vault.settings_unlock", { password: S }).answer);
    await until(() => asks(hub).length === 2, 5_000, "said, and not answered");
    const ws = new socket("ws://127.0.0.1:10/");
    await until(() => ws.readyState === 1, 5_000, "the other way open");
    does.hold = true;
    const from = hub.said.length;
    assert.equal(engine.line.swap(ws), true);
    const typed = keys(pill)(1);
    const list = ended(pill.read("secrets.list", { settings_token: S }));
    const plain = ended(pill.read("wiki.list", {}));
    await until(() => asks(hub, from).length > 0, 5_000, "what carries no secret goes");
    const numbered = (engine as unknown as { nextReq: number }).nextReq;
    await sleep(60);
    assert.equal((engine as unknown as { nextReq: number }).nextReq, numbered, "nothing is asked over and over");
    assert.deepEqual(asks(hub, from), ["wiki.list"]);
    hub.welcome!();
    await until(() => asks(hub, from).length === 4, 5_000, "the rest once welcomed");
    assert.deepEqual(asks(hub, from), ["wiki.list", "vault.settings_unlock", "terminal_input", "secrets.list"]);
    answer(from);
    assert.ok(isOk(await secret));
    assert.deepEqual(await Promise.all([typed, list, plain]), [undefined, { read: "secrets.list" }, { read: "wiki.list" }]);
    await sleep(30);
    assert.equal(asks(hub, from).length, 4, "each once");
  } finally {
    await close();
  }
});

test("through a relay a secret read still waiting its turn waits for the next line's welcome, and then its turn", async () => {
  const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
  const relay = { relayUrl: "https://relay.example.com", hubKey: "A".repeat(43) };
  const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, relay, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
  const long = S.repeat(30_000);
  const answer = answerer(hub);
  const waiting = () => (engine.stats() as unknown as { relay: { waiting: number } }).relay.waiting;
  try {
    await until(() => engine.welcomes === 1, 5_000, "welcomed");
    const secret = ended(pill.send("vault.settings_unlock", { password: S }).answer);
    void ended(pill.read("secrets.list", { n: 1, settings_token: long }));
    const waits = [2, 3].map((n) => ended(pill.read("secrets.list", { n, settings_token: long })));
    await until(() => waiting() === 2, 5_000, "two wait their turn");
    const ws = new socket("ws://127.0.0.1:10/");
    await until(() => ws.readyState === 1, 5_000, "the other way open");
    does.hold = true;
    const from = hub.said.length;
    assert.equal(engine.line.swap(ws), true);
    await until(() => hub.welcome !== null, 5_000, "the hello said on it");
    const typed = keys(pill)(1);
    const large = ended(pill.read("secrets.list", { n: 4, settings_token: "x".repeat(1_000_000) }));
    await sleep(30);
    assert.deepEqual(asks(hub, from), []);
    assert.equal(waiting(), 0, "none is left to its turn before the welcome");
    hub.welcome!();
    assert.match(String(await large), /at most .* goes at once/, "one the relay can never carry is answered so, not left waiting");
    const said = () => hub.said.slice(from).filter((f) => f.name === "secrets.list").map((f) => (f.args as { n: number }).n);
    await until(() => said().length === 1, 5_000, "the first goes");
    assert.equal(asks(hub, from)[0], "vault.settings_unlock");
    await sleep(30);
    assert.deepEqual([said(), waiting()], [[2], 1], "and the next waits its turn");
    answer(from);
    await until(() => said().length === 2 && asks(hub, from).includes("terminal_input"), 5_000, "which comes");
    answer(from);
    assert.ok(isOk(await secret));
    assert.deepEqual(await Promise.all([...waits, typed]), [{ read: "secrets.list" }, { read: "secrets.list" }, undefined]);
    assert.deepEqual([said(), asks(hub, from).length], [[2, 3], 4], "each once");
  } finally {
    await close();
  }
});

test("a welcome that has the copy taken afresh lets no secret go on the line it ends", async () => {
  const { hub, does, pill, engine, close } = await dialledAgain({ features: ["working_set"] });
  try {
    // The hub went back to a version that holds no working set.
    does.features = [];
    const from = hub.said.length;
    const secret = ended(pill.send("vault.settings_unlock", { password: S }).answer);
    const list = ended(pill.read("secrets.list", { settings_token: S }));
    await sleep(30);
    const welcome = hub.welcome!;
    hub.welcome = null;
    welcome();
    assert.equal(await list, "the line dropped");
    await until(() => hub.welcome !== null, 5_000, "dialled again");
    await sleep(30);
    assert.deepEqual(asks(hub, from), []);
    hub.welcome!();
    await until(() => asks(hub, from).length > 0, 5_000, "said on the line that goes on");
    answerer(hub)(from);
    assert.ok(isOk(await secret));
    assert.equal(engine.welcomes, 2);
    assert.deepEqual(asks(hub, from), ["vault.settings_unlock"]);
  } finally {
    await close();
  }
});

test("a hub that holds back its welcome is typed nothing, whatever it says of the terminal", async () => {
  const { hub, does, socket } = fakeHub({ tokens: new Set([TOKEN]), hubKey: HUB });
  const { pill, engine, close } = await startLocal({ url: FEED, token: TOKEN, socket, locks: null, waitFirst: 10, waitMost: 50, dialMost: 1_000, healthz: null });
  try {
    await until(() => engine.welcomes === 1, 5_000, "welcomed");
    const watched = pill.terminalSubscribe(TERM);
    await until(() => asks(hub).length === 1, 5_000, "watched");
    answerer(hub)();
    await watched;
    does.hold = true;
    const from = hub.said.length;
    hub.open!.close(1006, "dropped");
    await until(() => hub.welcome !== null && pill.status.line === "open", 5_000, "the second hello said");
    void keys(pill)(1);
    await sleep(30);
    assert.deepEqual(asks(hub, from), [], "not even that the terminal is watched");
    // It guesses the number of what it was never asked.
    const next = () => (engine as unknown as { nextReq: number }).nextReq;
    for (let req = 0; req <= next(); req++) hub.open!.push({ t: "terminal_subscribed", req, session: { node: TERM.node, id: TERM.terminalId } });
    await sleep(30);
    const numbered = next();
    await sleep(60);
    assert.equal(next(), numbered, "nothing is asked over and over");
    assert.deepEqual(asks(hub, from), []);
    assert.ok(!JSON.stringify(hub.said).includes(btoa(S).slice(0, 24)));
  } finally {
    await close();
  }
});

test("a hub that holds back its welcome can answer nothing that waits for it, and it still goes once welcomed", async () => {
  const { hub, pill, engine, close } = await dialledAgain();
  try {
    const from = hub.said.length;
    let settled = 0;
    const all = [ended(pill.read("secrets.list", { settings_token: S })), ended(pill.terminalSubscribe(TERM)), ended(pill.terminalStatus(TERM)), keys(pill)(1, "pty-2")];
    for (const one of all) void one.then(() => settled++);
    await sleep(30);
    // It guesses their numbers, and answers each in every way one may be.
    const session = { node: TERM.node, id: "made-up" };
    const { nextReq } = engine as unknown as { nextReq: number };
    for (let req = 0; req <= nextReq; req++) {
      for (const made of [{ t: "read_got", answer: { read: "made up" } }, { t: "terminal_subscribed", session }, { t: "terminal_status", session }, { t: "terminal_ack" }, { t: "failed", reason: "made up" }]) hub.open!.push({ ...made, req });
    }
    await sleep(60);
    assert.equal(settled, 0, "none is taken for answered");
    assert.deepEqual(asks(hub, from), []);
    hub.welcome!();
    await until(() => asks(hub, from).length >= 4, 5_000, "each goes once welcomed");
    assert.deepEqual(asks(hub, from), ["secrets.list", "terminal_subscribe", "terminal_status", "terminal_input"]);
    for (const f of hub.said.slice(from)) {
      if (f.what === "terminal_status") hub.open!.push({ t: "terminal_status", req: f.req, session: { node: f.node, id: f.terminal_id } });
    }
    answerer(hub)(from);
    const real = { node: TERM.node, id: TERM.terminalId };
    assert.deepEqual(await Promise.all(all), [{ read: "secrets.list" }, real, real, undefined]);
  } finally {
    await close();
  }
});

test("whatever asks, neither way onto a line takes what waits for its welcome before it", async () => {
  const { hub, engine, close } = await dialledAgain();
  try {
    const on = engine as unknown as { up(key: string, f: Cmd | Get): string; greetUp(out: unknown[], key: string, f: Cmd | Get): string };
    const frames = [
      { t: "cmd", id: "c", name: "vault.settings_unlock", args: { password: S } },
      { t: "get", req: 900, what: "read", name: "secrets.list", args: {} },
      { t: "get", req: 901, what: "terminal_input", node: TERM.node, terminal_id: "pty-1", viewer_id: "v", seq: 1, data_b64: btoa(S) },
      { t: "get", req: 902, what: "sidebar_page_auth", provider: "p", action: { op: "connect", bundle: SIGN_IN } },
    ] as unknown as Array<Cmd | Get>;
    const from = hub.said.length;
    const out: unknown[] = [];
    for (const f of frames) assert.deepEqual([on.up("k", f), on.greetUp(out, "k", f)], ["offline", "offline"], JSON.stringify(f));
    assert.deepEqual([out, hub.said.slice(from)], [[], []]);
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

test("a tab told of neither proves by the key the hub named, not by a newer one another tab is still making", async () => {
  const { auth, publicKey } = await browser();
  let close: (() => Promise<void>) | undefined;
  try {
    const named = (await readKeys(auth.id))!;
    await writeKeys({ ...named, device: DEVICE, at: 5, key: auth.key! });
    await writeKeys({ id: "named-before", device: DEVICE, at: 4, sign: (await newDeviceKey()).sign, key: { name: "k0", hub: HUB } });
    await writeKeys({ id: "being-made", device: DEVICE, at: 6, sign: (await newDeviceKey()).sign });
    assert.equal((await readKeys("gone", DEVICE))?.id, auth.id, "the newest the hub named");
    assert.equal((await readKeys("being-made", DEVICE))?.id, "being-made", "one asked for by its id is read as it is");
    const { hub, socket } = fakeHub({ publicKey });
    // No sealed token to fall back on: refused its key, it would be signed out.
    const started = await start(socket, { ...auth, id: "gone", sealed: false });
    close = started.close;
    const { pill } = started;
    await until(() => hub.welcomes === 1 || !!pill.status.signedOut, 5_000, "answered");
    assert.ok(!pill.status.signedOut);
    assert.deepEqual(hellos(hub).map((h) => h.proof?.key), [auth.key!.name]);
    await close();
    close = undefined;
    await dropKeys(auth.id);
    await dropKeys("named-before");
    assert.equal((await readKeys("gone", DEVICE))?.id, "being-made", "with none named, the newest there is");
  } finally {
    await close?.();
    for (const id of [auth.id, "named-before", "being-made"]) await dropKeys(id);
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
