// A line through a relay in fewer round trips: the end-to-end hello in the WebSocket upgrade, the line's own hello
// inside it (`PLK3`), and the region the hub is in (`RelayHint`). Against the vectors the Rust side is pinned to
// (pill/vendor/pill-link/web/test/vectors-v3.json), and a relay and hub made up here from the spec
// (pill/vendor/pill-link/docs/protocol.md, "The hello in the upgrade" and "Version 3"). The real ones are met in
// crates/hub/tests/link/relay.rs and relay.test.ts.

import { test } from "node:test";
import type { TestContext } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import { startLocal } from "../src/local.js";
import { MultiLine } from "../src/multiline.js";
import {
  CARRIED_PROTOCOL,
  HubKeyMismatchError,
  Initiator,
  KIND_FINAL,
  MAGIC_V2,
  MAGIC_V3,
  MAX_EARLY,
  PillLinkTunnel,
  base64urlDecode,
  base64urlEncode,
  concat,
} from "../src/pill_link/tunnel.js";
import type { DialNews, EarlyKey } from "../src/pill_link/tunnel.js";
import { e2eSocket, forgetRelayHints, hubGaveEarlyKey, readRelayHint, relayHint, relaySocket, rememberRelayHint, watchRelayHints } from "../src/relay.js";
import type { RelayHint } from "../src/relay.js";
import { relayRoute } from "../src/routes.js";
import type { LastRoute } from "../src/routes.js";
import { PILL, until } from "./hub.js";

const text = new TextEncoder();
const RELAY = "https://relay.test";
const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;
type Bytes = Uint8Array<ArrayBuffer>;

// ------------------------------------------------------------------ the vectors

const v = JSON.parse(readFileSync(resolve(PILL, "vendor/pill-link/web/test/vectors-v3.json"), "utf8")) as Record<string, string> & {
  ts: number;
  max_fragment: number;
  fragment: number;
  early: string[];
  client_to_hub: { kind: number; data: string; sealed: string }[];
  hub_to_client: { kind: number; data: string; sealed: string }[];
};
const b = base64urlDecode;
const TO: EarlyKey = { id: b(v.hub_early_key_id!), key: b(v.hub_early_key!) };
const vectors = () => Initiator.create(v.hub_key!, b(v.client_ephemeral_secret!), { maxFragment: v.max_fragment, early: { to: TO, messages: v.early.map(b) }, now: v.ts });

test("version 3: the hello, the session and its frames are the Rust side's, byte for byte", async () => {
  const init = await vectors();
  assert.equal(init.version, 3);
  assert.equal(base64urlEncode(init.hello()), v.hello);
  const session = await init.finish(b(v.reply!));
  assert.deepEqual([session.version, session.fragment, session.earlyTaken], [3, v.fragment, true]);
  assert.equal(base64urlEncode(session.sessionId), v.session_id);
  const sealed = await Promise.all(v.client_to_hub.map((f) => session.sealer.sealAsync(f.kind, b(f.data))));
  assert.deepEqual(sealed.map(base64urlEncode), v.client_to_hub.map((f) => f.sealed));
  const opened = await Promise.all(v.hub_to_client.map((f) => session.opener.openAsync(b(f.sealed))));
  assert.deepEqual(opened.map((o) => base64urlEncode(o.data)), v.hub_to_client.map((f) => f.data));
  // Not read: a session of the ephemeral keys alone, so a hub that lost the key can make it too.
  const declined = await (await vectors()).finish(b(v.reply_not_taken!));
  assert.equal(declined.earlyTaken, false);
  assert.equal(base64urlEncode(declined.sessionId), v.session_id_not_taken);
});

test("version 3: a reply changed anywhere, or of another version, is refused", async () => {
  const reply = b(v.reply!);
  for (let i = 0; i < reply.length; i++) {
    const changed = reply.slice();
    changed[i]! ^= 1;
    await assert.rejects((await vectors()).finish(changed), `byte ${i}`);
  }
  // `taken` alone: as good as read, or as good as lost, and the hub signed neither.
  const lied = reply.slice();
  lied[41] = 0;
  await assert.rejects((await vectors()).finish(lied), HubKeyMismatchError);
  const older = JSON.parse(readFileSync(resolve(PILL, "vendor/pill-link/web/test/vectors-v2.json"), "utf8")) as { reply: string };
  await assert.rejects((await vectors()).finish(b(older.reply)), /malformed/);
});

test("more than a hello carries is not said early", async () => {
  const make = (messages: Uint8Array[], to = TO) => Initiator.create(v.hub_key!, undefined, { maxFragment: 1 << 16, early: { to, messages } });
  const most = MAX_EARLY - 16 - 4;
  assert.equal((await make([new Uint8Array(most)])).hello().length, 57 + MAX_EARLY);
  for (const early of [[new Uint8Array(most + 1)], [], Array.from({ length: 17 }, () => new Uint8Array(1))]) {
    const init = await make(early);
    assert.equal(init.version, 2);
    assert.equal(init.hello().length, 41);
  }
  // Nor to what is no key: one of another length, and one that agrees on nothing.
  for (const to of [{ ...TO, id: new Uint8Array(7) }, { ...TO, key: new Uint8Array(31) }, { ...TO, key: new Uint8Array(32) }]) assert.equal((await make([new Uint8Array(1)], to)).version, 2);
});

// ------------------------------------------------------------------ a relay and a hub made up here

const sha256 = async (...parts: Uint8Array[]): Promise<Bytes> => new Uint8Array(await crypto.subtle.digest("SHA-256", concat(...parts)));
async function hkdf(ikm: Uint8Array, salt: Uint8Array, info: string, bytes: number): Promise<Bytes> {
  const key = await crypto.subtle.importKey("raw", ikm as BufferSource, "HKDF", false, ["deriveBits"]);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: salt as BufferSource, info: text.encode(info) }, key, bytes * 8));
}
const u32 = (n: number): Bytes => new Uint8Array(new Uint32Array([n]).buffer).reverse() as Bytes;
const aes = (n: number, aad: Uint8Array) => {
  const iv = new Uint8Array(12);
  new DataView(iv.buffer).setBigUint64(4, BigInt(n));
  return { name: "AES-GCM", iv, additionalData: aad as BufferSource, tagLength: 128 };
};
const aesKey = (raw: Uint8Array) => crypto.subtle.importKey("raw", raw as BufferSource, { name: "AES-GCM" }, false, ["encrypt", "decrypt"]);
const starts = (bytes: Uint8Array, magic: Uint8Array) => magic.every((c, i) => bytes[i] === c);

interface Behaviour {
  /** The relay: passes on a carried hello; ignores it, naming no subprotocol; or fails the upgrade, as Chromium does over that; or has no such hub; or is not reached at all. */
  relay: "carries" | "ignores" | "fails" | "offline" | "down";
  /** The hub: reads version 3's early data; has the key and does not (a clock that is off); or knows no version 3. */
  hub: "reads" | "declines" | "older";
}

/** One dial of the line, as the relay and the hub saw it. */
interface Dial {
  url: string;
  offered: string[];
  /** Frames on the socket before the hub's reply went. */
  sentHello: boolean;
  version: number;
  /** What the hub was told, in order, as JSON; `early`: how many of it in the hello. */
  heard: Array<Record<string, unknown>>;
  early: number;
  say(frame: object): Promise<void>;
  shut(code: number, reason?: string): void;
  closed: boolean;
}

/** `frame` as the feed packs it: its version, no flags, its JSON. */
const packed = (frame: object): Bytes => concat(new Uint8Array([1, 0]), text.encode(JSON.stringify(frame)));
const unpacked = (bytes: Uint8Array): Record<string, unknown> => JSON.parse(new TextDecoder().decode(bytes.subarray(2))) as Record<string, unknown>;

/** `onDial`: called as each dial is made (which it is, from 1), before anything of its answer. */
async function world(t: TestContext, behaviour: Behaviour, onHello?: (dial: Dial) => void, onDial?: (n: number) => void) {
  const pair = (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"])) as CryptoKeyPair;
  const pub = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  const dials: Dial[] = [];
  /** The hub's key for early messages: the one it has now, and no other. */
  let early!: { id: Bytes; key: Bytes; secret: CryptoKey };
  /** The hub starts again, or a day passes: another key. */
  const turn = async () => {
    const made = (await crypto.subtle.generateKey({ name: "X25519" }, true, ["deriveBits"])) as CryptoKeyPair;
    early = { id: crypto.getRandomValues(new Uint8Array(8)), key: new Uint8Array(await crypto.subtle.exportKey("raw", made.publicKey)), secret: made.privateKey };
  };
  await turn();
  const given = () => ({ id: base64urlEncode(early.id), key: base64urlEncode(early.key), ttl_ms: 24 * 60 * 60_000 });

  const agree = async (key: CryptoKey, peer: Uint8Array) => {
    const other = await crypto.subtle.importKey("raw", peer as BufferSource, { name: "X25519" }, false, []);
    return new Uint8Array(await crypto.subtle.deriveBits({ name: "X25519", public: other }, key, 256));
  };

  /** The hub's answer to a hello: null, it refuses it. */
  const answer = async (hello: Uint8Array) => {
    const v3 = starts(hello, MAGIC_V3);
    if (v3 && behaviour.hub === "older") return null;
    assert.ok(v3 || starts(hello, MAGIC_V2));
    const client = hello.slice(5, 37);
    const eph = (await crypto.subtle.generateKey({ name: "X25519" }, true, ["deriveBits"])) as CryptoKeyPair;
    const ephPub = new Uint8Array(await crypto.subtle.exportKey("raw", eph.publicKey));
    const fragment = u32(64 * 1024);
    const said: Uint8Array[] = [];
    let ikm: Uint8Array = await agree(eph.privateKey, client);
    let tail: Uint8Array = new Uint8Array();
    let transcript: Uint8Array = hello;
    if (v3) {
      const head = hello.slice(0, 57);
      if (base64urlEncode(head.slice(49)) === base64urlEncode(early.id)) {
        const es = await agree(early.secret, client);
        const key = await aesKey(await hkdf(es, await sha256(text.encode("pill-link/v3/e2e-early"), pub, early.key, head), "pill-link/v3 early", 32));
        const plain = new Uint8Array(await crypto.subtle.decrypt(aes(0, head), key, hello.slice(57)));
        assert.ok(Math.abs(Number(new DataView(head.buffer).getBigUint64(41)) - Date.now()) < 60_000);
        if (behaviour.hub === "reads") {
          for (let at = 0; at < plain.length; ) {
            const len = new DataView(plain.buffer).getUint32(at);
            said.push(plain.slice(at + 4, at + 4 + len));
            at += 4 + len;
          }
          ikm = concat(ikm, es);
        }
      }
      tail = new Uint8Array([said.length ? 1 : 0]);
      transcript = await sha256(hello);
    }
    const n = v3 ? "v3" : "v2";
    const th = await sha256(text.encode(`pill-link/${n}/e2e-transcript`), pub, transcript, ephPub, fragment, tail);
    const sig = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, pair.privateKey, concat(text.encode(`pill-link/${n}/e2e-signature`), th)));
    const up = await aesKey(await hkdf(ikm, th, `pill-link/${n} c2h`, 32));
    const down = await aesKey(await hkdf(ikm, th, `pill-link/${n} h2c`, 32));
    return { reply: concat(v3 ? MAGIC_V3 : MAGIC_V2, new Uint8Array([2]), ephPub, fragment, tail, sig), up, down, early: said, version: v3 ? 3 : 2 };
  };

  class Socket {
    readyState = 0;
    protocol = "";
    bufferedAmount = 0;
    binaryType = "arraybuffer";
    onopen: ((e: unknown) => void) | null = null;
    onmessage: ((e: unknown) => void) | null = null;
    onclose: ((e: unknown) => void) | null = null;
    onerror: ((e: unknown) => void) | null = null;
    private chain: Promise<unknown> = Promise.resolve();
    private up: CryptoKey | null = null;
    private read = 0;
    readonly dial: Dial;
    constructor(url: string, protocols: string[] = []) {
      let down: CryptoKey | null = null;
      let sent = 0;
      this.dial = {
        url, offered: protocols, sentHello: false, version: 0, heard: [], early: 0, closed: false,
        say: async (frame) => {
          const at = sent++;
          this.deliver(new Uint8Array(await crypto.subtle.encrypt(aes(at, MAGIC_V2), down!, concat(new Uint8Array([KIND_FINAL]), packed(frame)))));
        },
        shut: (code, reason = "") => this.end(code, reason),
      };
      dials.push(this.dial);
      onDial?.(dials.length);
      const hello = async (bytes: Uint8Array) => {
        const done = await answer(bytes);
        if (!done) return this.end(4000, "handshake failed");
        this.up = done.up;
        down = done.down;
        this.dial.version = done.version;
        this.dial.early = done.early.length;
        this.deliver(done.reply);
        for (const message of done.early) this.hears(message);
      };
      this.hello = hello;
      setTimeout(() => {
        if (this.readyState !== 0) return;
        if (behaviour.relay === "down" || (protocols.length && behaviour.relay === "fails")) return this.end(1006, "");
        this.readyState = 1;
        const carried = protocols.length > 0 && behaviour.relay === "carries";
        if (carried) {
          this.protocol = CARRIED_PROTOCOL;
          assert.deepEqual([protocols.length, protocols[0]], [2, CARRIED_PROTOCOL]);
          this.chain = this.chain.then(() => hello(base64urlDecode(protocols[1]!.slice(5))));
        }
        if (behaviour.relay === "offline") this.protocol = CARRIED_PROTOCOL;
        this.onopen?.({ type: "open" });
        if (behaviour.relay === "offline") this.end(4004, "hub offline");
      }, 1);
    }
    private readonly hello: (bytes: Uint8Array) => Promise<void>;
    private hears(message: Uint8Array) {
      const frame = unpacked(message);
      this.dial.heard.push(frame);
      if (frame.t === "hello") onHello?.(this.dial);
    }
    send(data: Uint8Array) {
      const bytes = new Uint8Array(data);
      this.chain = this.chain.then(async () => {
        if (!this.up) {
          this.dial.sentHello = true;
          return this.hello(bytes);
        }
        const plain = new Uint8Array(await crypto.subtle.decrypt(aes(this.read++, MAGIC_V2), this.up, bytes));
        if (plain[0] === KIND_FINAL) this.hears(plain.subarray(1));
      });
    }
    private deliver(bytes: Uint8Array) {
      if (this.readyState === 1) this.onmessage?.({ type: "message", data: bytes.slice().buffer });
    }
    private end(code: number, reason: string) {
      if (this.readyState === 3) return;
      this.readyState = 3;
      this.dial.closed = true;
      this.onclose?.({ type: "close", code, reason });
    }
    close(code = 1000, reason = "") {
      if (this.readyState < 2) setTimeout(() => this.end(code, reason), 0);
    }
  }

  const before = { WebSocket: globalThis.WebSocket, fetch: globalThis.fetch };
  const asked: string[] = [];
  const status = { headers: { "X-Pill-Relay-Hello": "1", "X-Pill-Relay-Region": "weur" } as Record<string, string>, online: true, code: 200 };
  globalThis.WebSocket = Socket as unknown as typeof WebSocket;
  globalThis.fetch = (async (url: string) => {
    asked.push(url);
    return new Response(JSON.stringify({ online: status.online }), { status: status.code, headers: status.headers });
  }) as typeof fetch;
  forgetRelayHints();
  t.after(() => {
    Object.assign(globalThis, before);
    forgetRelayHints();
  });
  const hubKey = base64urlEncode(pub);
  return { target: { relayUrl: RELAY, hubKey }, hubKey, dials, asked, status, behaviour, given, turn, to: (): EarlyKey => ({ id: early.id, key: early.key }), hint: (): RelayHint => ({ hello: true, early: { id: given().id, key: given().key, until: Date.now() + 60 * 60_000 }, at: Date.now() }) };
}

const HELLO = packed({ t: "hello", token: "x" });
const OPEN = packed({ t: "open", thread: "a", have: 1 });

// ------------------------------------------------------------------ the tunnel

test("each way a hello can go, what is said early is heard once, first, and before anything else", async (t) => {
  for (const relay of ["carries", "ignores"] as const) {
    for (const hub of ["reads", "declines", "older"] as const) {
      const w = await world(t, { relay, hub });
      const news: DialNews[] = [];
      const tunnel = await PillLinkTunnel.connect(RELAY, w.hubKey, { carry: true, region: "weur", early: { to: w.to(), messages: () => [HELLO, OPEN] }, told: (n) => news.push(n) });
      const what = `${relay}, ${hub}`;
      const last = w.dials.at(-1)!;
      assert.equal(w.dials.length, hub === "older" ? 2 : 1, what);
      assert.match(last.url, /^wss:\/\/relay\.test\/v1\/tunnel\/[a-z2-7]{32}\?r=weur$/);
      assert.equal(last.sentHello, relay === "ignores", what);
      assert.equal(last.version, hub === "older" ? 2 : 3, what);
      assert.equal(last.early, hub === "reads" ? 2 : 0, what);
      const each = relay === "carries" ? "carried" : "uncarried";
      assert.deepEqual(news, hub === "older" ? [each, "early_refused", each] : [each, hub === "reads" ? "early_taken" : "early_declined"], what);
      // A hub that refused the version is told nothing yet: its caller says it all, as ever.
      assert.equal(tunnel.saidEarly !== null, hub !== "older", what);
      tunnel.send(packed({ t: "ping", n: 1 }));
      const said = hub === "older" ? ["ping"] : ["hello", "open", "ping"];
      await until(() => last.heard.length === said.length, 5_000, what);
      assert.deepEqual(last.heard.map((f) => f.t), said, what);
      await last.say({ t: "pong", n: 1 });
      assert.deepEqual(unpacked((await tunnel.recv())!), { t: "pong", n: 1 });
      tunnel.close();
    }
  }
});

test("without a hint, nothing is offered: a dial is as it was", async (t) => {
  const w = await world(t, { relay: "fails", hub: "reads" });
  const tunnel = await PillLinkTunnel.connect(RELAY, w.hubKey);
  assert.deepEqual([w.dials[0]!.offered, w.dials[0]!.version, w.dials[0]!.url.includes("?")], [[], 2, false]);
  tunnel.close();
});

test("a relay that refuses the tunnel is heard, though the hello went with the upgrade", async (t) => {
  const w = await world(t, { relay: "offline", hub: "reads" });
  const news: DialNews[] = [];
  const dialled = PillLinkTunnel.connect(RELAY, w.hubKey, { carry: true, told: (n) => news.push(n) });
  await assert.rejects(dialled, (e: unknown) => (e as { code: number }).code === 4004);
  assert.ok(!news.includes("uncarried"), "no reason to give up on carrying it");
});

// ------------------------------------------------------------------ what is known of a relay

/** Opens a line of `relaySocket`'s; resolves once open, or closed. */
async function line(target: { relayUrl: string; hubKey: string }, early?: () => Uint8Array[] | null) {
  const Socket = relaySocket(target, {}, early ? { early } : {});
  const ws = new Socket("x");
  const opened = await new Promise<boolean>((done) => {
    ws.onopen = () => done(true);
    ws.onclose = () => done(false);
  });
  return { ws: ws as WebSocket & { saidEarly: readonly Uint8Array[] | null }, opened };
}

test("a relay is asked what it can do once a line is open, and the next dial goes by it", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" });
  const first = await line(w.target);
  assert.deepEqual(w.dials[0]!.offered, []);
  await until(() => relayHint(w.target) !== null, 5_000, "the relay's answer");
  assert.match(w.asked[0]!, /^https:\/\/relay\.test\/v1\/hub\/[a-z2-7]{32}\/status$/);
  assert.partialDeepStrictEqual(relayHint(w.target), { region: "weur", hello: true });
  first.ws.close();

  hubGaveEarlyKey(w.target, w.given());
  const early = [HELLO];
  const second = await line(w.target, () => early);
  assert.equal(second.ws.saidEarly, early);
  assert.match(w.dials[1]!.url, /\?r=weur$/);
  assert.equal(w.dials[1]!.sentHello, false);
  assert.deepEqual(w.dials[1]!.heard, [{ t: "hello", token: "x" }]);
  assert.equal(w.asked.length, 1, "not asked again within the hour");
  second.ws.close();

  // The hub moved, and the hour is up.
  w.status.headers["X-Pill-Relay-Region"] = "me";
  t.mock.timers.enable({ apis: ["Date"], now: Date.now() + 61 * 60_000 });
  (await line(w.target)).ws.close();
  await until(() => relayHint(w.target)?.region === "me", 5_000, "the new region");
  assert.match(w.asked[1]!, /\/status\?r=weur$/);
  assert.equal(relayHint(w.target)!.early!.id, w.given().id, "what the hub said stands");
  t.mock.timers.reset();
});

test("a relay's answer that is no help changes nothing it should not", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" });
  const kept: RelayHint = { ...w.hint(), region: "weur", at: 1 };
  const ask = async () => {
    forgetRelayHints();
    rememberRelayHint(w.target, kept);
    const { ws } = await line(w.target);
    await new Promise((r) => setTimeout(r, 30));
    ws.close();
    return relayHint(w.target)!;
  };
  w.status.code = 503;
  assert.deepEqual(await ask(), kept);
  w.status.code = 200;
  // Offline for a moment: the region it was in is still the best guess.
  w.status.headers = { "X-Pill-Relay-Hello": "1" };
  w.status.online = false;
  assert.partialDeepStrictEqual(await ask(), { region: "weur", hello: true });
  // A relay with no regions, and one that is no longer to be offered hellos.
  w.status.online = true;
  w.status.headers = { "X-Pill-Relay-Region": "no such place!" };
  const after = await ask();
  assert.deepEqual([after.region, after.hello, after.early], [undefined, undefined, kept.early]);
});

test("dials that fail with the hello in them are given up on after two, for ten minutes and then for a day, whatever the relay says it takes", async (t) => {
  // The relay takes it and says so throughout; this browser, or a proxy on the way, does not.
  const w = await world(t, { relay: "fails", hub: "reads" });
  const start = Date.now();
  t.mock.timers.enable({ apis: ["Date"], now: start });
  rememberRelayHint(w.target, { hello: true, region: "me", at: 1 });
  const opened: boolean[] = [];
  for (let n = 0; n < 9; n++) {
    const got = await line(w.target);
    opened.push(got.opened);
    if (got.opened) await until(() => relayHint(w.target)!.at === start, 5_000, "the relay's word");
    got.ws.close();
  }
  assert.deepEqual(opened, [false, false, ...Array(7).fill(true)], "one failure may be the network; two cost no more than two");
  assert.partialDeepStrictEqual(relayHint(w.target), { region: "weur", hello: true });

  // Kept with the way, so the next start does not find out again.
  const restart = () => {
    const kept = JSON.parse(JSON.stringify(relayHint(w.target))) as RelayHint;
    forgetRelayHints();
    rememberRelayHint(w.target, kept);
    assert.deepEqual(relayHint(w.target), kept);
  };
  const four = async () => {
    const opened = [];
    for (let n = 0; n < 4; n++) {
      const got = await line(w.target);
      opened.push(got.opened);
      got.ws.close();
    }
    return opened;
  };
  restart();
  t.mock.timers.setTime(start + 10 * MINUTE - 1);
  assert.deepEqual(await four(), [true, true, true, true]);
  // Ten minutes later it is tried once more, and two dials are all that costs: the way opens without it, so a day now.
  restart();
  t.mock.timers.setTime(start + 10 * MINUTE);
  assert.deepEqual(await four(), [false, false, true, true]);
  assert.equal(relayHint(w.target)!.noCarry, start + 10 * MINUTE + DAY);
  t.mock.timers.setTime(start + 10 * MINUTE + DAY - 1);
  assert.deepEqual(await four(), [true, true, true, true]);
  // A day at a time from then on.
  t.mock.timers.setTime(start + 10 * MINUTE + DAY);
  assert.deepEqual(await four(), [false, false, true, true]);
  assert.equal(relayHint(w.target)!.noCarry, start + 10 * MINUTE + 2 * DAY);
  // One that is carried after all, and what went before counts for nothing.
  w.behaviour.relay = "carries";
  t.mock.timers.setTime(start + 10 * MINUTE + 2 * DAY);
  assert.deepEqual(await four(), [true, true, true, true]);
  assert.deepEqual([relayHint(w.target)!.noCarry, relayHint(w.target)!.opensWithout], [undefined, undefined]);
  w.behaviour.relay = "fails";
  assert.deepEqual(await four(), [false, false, true, true]);
  assert.equal(relayHint(w.target)!.noCarry, start + 20 * MINUTE + 2 * DAY);
  t.mock.timers.reset();
});

test("a network that is down for a while, short or long, does not end carried hellos for a day", async (t) => {
  // The relay and the browser carry hellos throughout; for `down` nothing opens, dialled every half minute.
  for (const down of [1, 45]) {
    const w = await world(t, { relay: "down", hub: "reads" });
    const start = Date.now();
    t.mock.timers.enable({ apis: ["Date"], now: start });
    rememberRelayHint(w.target, { ...w.hint(), region: "weur" });
    let now = start;
    for (; now < start + down * MINUTE; now += MINUTE / 2) {
      t.mock.timers.setTime(now);
      assert.equal((await line(w.target)).opened, false);
      const { noCarry, opensWithout } = relayHint(w.target)!;
      assert.ok((noCarry ?? 0) <= now + 10 * MINUTE && !opensWithout, `down for ${down} minutes`);
    }
    assert.ok(relayHint(w.target)!.noCarry! > now, "left out for now");
    w.behaviour.relay = "carries";
    t.mock.timers.setTime(now);
    const plain = await line(w.target);
    assert.deepEqual([plain.opened, w.dials.at(-1)!.offered.length], [true, 0]);
    plain.ws.close();
    // Ten minutes on at most, and for good.
    for (const later of [10, 11, 12]) {
      t.mock.timers.setTime(now + later * MINUTE);
      const { ws, opened } = await line(w.target);
      assert.deepEqual([opened, w.dials.at(-1)!.offered.length, w.dials.at(-1)!.sentHello], [true, 2, false]);
      ws.close();
    }
    assert.deepEqual([relayHint(w.target)!.noCarry, relayHint(w.target)!.opensWithout], [undefined, undefined]);
    t.mock.timers.reset();
  }
});

test("a relay that passes no hello on is sent none for a day", async (t) => {
  const w = await world(t, { relay: "ignores", hub: "reads" });
  rememberRelayHint(w.target, w.hint());
  (await line(w.target)).ws.close();
  (await line(w.target)).ws.close();
  assert.deepEqual(w.dials.map((d) => d.offered.length), [2, 0]);
});

test("a dial its owner closed is no failure of the hello in it", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" });
  rememberRelayHint(w.target, w.hint());
  const Socket = relaySocket(w.target, {}, {});
  for (let n = 0; n < 5; n++) {
    const ws = new Socket("x");
    // Once it is being dialled, and before it opens.
    await until(() => w.dials.length === n + 1, 5_000, "a dial");
    ws.close();
    await new Promise((r) => setTimeout(r, 5));
  }
  assert.equal(relayHint(w.target)!.noCarry, undefined);
  const { ws } = await line(w.target);
  assert.equal(w.dials.at(-1)!.offered.length, 2);
  ws.close();
});

test("a hub gone back to an older version is said nothing early after the dial that shows it", async (t) => {
  const w = await world(t, { relay: "carries", hub: "older" });
  rememberRelayHint(w.target, w.hint());
  const { ws, opened } = await line(w.target, () => [HELLO]);
  assert.deepEqual([opened, ws.saidEarly, w.dials.length], [true, null, 2]);
  assert.equal(relayHint(w.target)!.early, undefined);
  ws.close();
});

test("a hub that lost the key takes the hello on the same line; one that never reads it is said nothing more to that key", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" });
  rememberRelayHint(w.target, w.hint());
  const dial = async () => {
    const { ws, opened } = await line(w.target, () => [HELLO]);
    assert.equal(opened, true);
    const dial = w.dials.at(-1)!;
    if (dial.version === 3) await until(() => dial.heard.length === 1, 5_000, "the hello, once");
    ws.close();
    return [dial.version, dial.early];
  };
  // The hub starts again: nothing is refused, no line is lost, and the welcome's new key is as good as the first.
  await w.turn();
  assert.deepEqual(await dial(), [3, 0]);
  hubGaveEarlyKey(w.target, w.given());
  assert.deepEqual(await dial(), [3, 1]);
  assert.equal(w.dials.length, 2, "each on the line it was dialled");

  // This device's clock is off: the hub reads none of it, and its welcome gives the same key each time.
  w.behaviour.hub = "declines";
  const versions = [];
  for (let n = 0; n < 5; n++) {
    versions.push((await dial())[0]);
    hubGaveEarlyKey(w.target, w.given());
  }
  assert.deepEqual(versions, [3, 3, 2, 2, 2]);
  // The next key is tried afresh, and one read in between starts the count again.
  await w.turn();
  hubGaveEarlyKey(w.target, w.given());
  assert.equal((await dial())[0], 3);
  w.behaviour.hub = "reads";
  assert.deepEqual(await dial(), [3, 1]);
  assert.equal(relayHint(w.target)!.early!.refused, undefined);
});

test("a key past its time is said nothing", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" });
  hubGaveEarlyKey(w.target, { ...w.given(), ttl_ms: 60_000 });
  t.mock.timers.enable({ apis: ["Date"], now: Date.now() + 61_000 });
  const { ws } = await line(w.target, () => [HELLO]);
  assert.equal(w.dials[0]!.version, 2);
  ws.close();
  t.mock.timers.reset();
});

test("a hint read from the device is taken only when it is one", () => {
  for (const bad of [null, 1, "x", {}, { at: "1" }, { at: Number.NaN }]) assert.equal(readRelayHint(bad), null);
  const early = { id: "A".repeat(11), key: "B".repeat(43), until: Date.now() + 60_000 };
  // `early: true` is what a build from before the key kept.
  for (const bad of [true, 1, {}, { ...early, id: "A" }, { ...early, key: `${"B".repeat(42)}=` }, { ...early, until: "x" }, { ...early, until: Date.now() - 1 }, { ...early, until: Date.now() + 1e12 }]) {
    assert.deepEqual(readRelayHint({ at: 1, region: "a&b=c", hello: "yes", noCarry: Date.now() + 1e12, opensWithout: 1, early: bad, more: 2 }), { at: 1 });
  }
  const good = { at: 1, region: "weur", hello: true, noCarry: Date.now() + 60_000, opensWithout: true, early: { ...early, refused: 1 } };
  assert.deepEqual(readRelayHint(good), good);
});

test("a welcome that comes before anyone listens waits for them", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" }, (dial) => void dial.say({ t: "welcome" }));
  rememberRelayHint(w.target, w.hint());
  const { ws } = await line(w.target, () => [HELLO]);
  await new Promise((r) => setTimeout(r, 30));
  const got = await new Promise<ArrayBuffer>((done) => (ws.onmessage = (e: MessageEvent) => done(e.data as ArrayBuffer)));
  assert.deepEqual(unpacked(new Uint8Array(got)), { t: "welcome" });
  ws.close();
});

test("a socket closed with its welcome waiting for a listener waits no more, and tells nobody", async (t) => {
  for (const by of ["owner", "hub"] as const) {
    const w = await world(t, { relay: "carries", hub: "reads" }, (dial) => void dial.say({ t: "welcome" }));
    rememberRelayHint(w.target, w.hint());
    const { ws } = await line(w.target, () => [HELLO]);
    const inner = ws as unknown as { listening: unknown; ended(code: number, reason: string, failed: boolean): void };
    await until(() => inner.listening !== null, 5_000, "the welcome waiting");
    if (by === "owner") ws.close();
    else inner.ended(1006, "gone", true);
    await until(() => inner.listening === null, 5_000, "let go");
    let told = 0;
    ws.onmessage = () => told++;
    await new Promise((r) => setTimeout(r, 10));
    assert.equal(told, 0, by);
  }
});

// ------------------------------------------------------------------ the engine

const PROJECT = "prj_01JD0000000000000000000002";
const OTHER = "prj_01JD0000000000000000000003";
type Given = { id: string; key: string; ttl_ms: number };
const welcome = (given?: Given) => ({ t: "welcome", member: "m", rev: 5, batch_ms: 1, screenful: 1, warm_most: 1, version: 1, features: [], ...(given ? { relay_early_key: given } : {}) });
/** Welcomes each hello, giving the key `given` says (none: a hub from before it). */
const greets = (given: () => Given | undefined) => (dial: Dial) => void dial.say(welcome(given())).then(() => dial.say({ t: "caught_up", rev: 5 }));
/** A world whose hub does. */
async function greeting(t: TestContext, onDial?: (n: number) => void) {
  const w: Awaited<ReturnType<typeof world>> = await world(t, { relay: "carries", hub: "reads" }, greets(() => w.given()), onDial);
  return w;
}
const quick = { waitFirst: 20, waitMost: 50, dialMost: 5_000 };

for (const routes of [undefined, []]) {
  test(`the engine's hello goes early once its hub takes one there, and is said once (${routes ? "many ways" : "one way"})`, async (t) => {
    const w = await greeting(t);
    const { pill, engine, close } = await startLocal({ url: `${RELAY}/pair/hub`, token: "tok", project: PROJECT, relay: w.target, ...(routes ? { routes } : {}), ...quick });
    try {
      await until(() => pill.status.caughtUp, 5_000, "caught up");
      assert.deepEqual([w.dials[0]!.version, w.dials[0]!.heard[0]!.t], [2, "hello"]);
      await until(() => relayHint(w.target)?.hello === true && relayHint(w.target)?.early !== undefined, 5_000, "what the relay and the hub can do");

      w.dials[0]!.shut(1006);
      await until(() => engine.welcomes === 2 && pill.status.caughtUp, 5_000, "caught up again");
      const [, again] = w.dials;
      assert.deepEqual([again!.version, again!.sentHello, again!.early], [3, false, 1]);
      assert.partialDeepStrictEqual(again!.heard[0], { t: "hello", token: "tok", project: PROJECT });
      await until(() => again!.heard.some((f) => f.t === "ping"), 5_000, "a ping, to time the line by");
      assert.equal(again!.heard.filter((f) => f.t === "hello").length, 1);
      assert.equal(w.dials.length, 2);
    } finally {
      await close();
    }
  });
}

test("what changed while the line was dialled is said when it opens", async (t) => {
  const w = await greeting(t);
  rememberRelayHint(w.target, w.hint());
  const { pill, engine, close } = await startLocal({ url: `${RELAY}/pair/hub`, token: "tok", project: PROJECT, relay: w.target, ...quick });
  try {
    // Dialled as the engine started: its hello is on its way with the project it had.
    engine.handle({ op: "view", project: OTHER } as never);
    await until(() => pill.status.caughtUp, 5_000, "caught up");
    await until(() => w.dials[0]!.heard.length >= 2, 5_000, "the rest");
    const [hello, ...rest] = w.dials[0]!.heard;
    if (hello!.project === PROJECT) assert.deepEqual(rest[0], { t: "view", project: OTHER });
    else assert.equal(hello!.project, OTHER);
    assert.equal(w.dials.length, 1);
  } finally {
    await close();
  }
});

test("an early hello that no longer says what the device holds is never built on: the line is dialled again", async (t) => {
  let held = 0;
  let copy!: { have: { core: number } };
  // Changed as the first dial is made: its hello is sealed by then, and the line cannot have opened yet.
  const w = await greeting(t, (n) => {
    if (n === 1) copy.have.core = held + 7;
  });
  rememberRelayHint(w.target, w.hint());
  const { engine, pill, close } = await startLocal({ url: `${RELAY}/pair/hub`, token: "tok", relay: w.target, ...quick, offline: true } as never);
  try {
    copy = (engine as unknown as { copy: typeof copy }).copy;
    held = copy.have.core;
    const line = (engine as unknown as { line: { dial(): void } }).line;
    line.dial();
    await until(() => pill.status.caughtUp, 5_000, "caught up");
    assert.equal(w.dials.length, 2);
    assert.equal((w.dials[0]!.heard[0]!.have as { core: number }).core, held);
    assert.equal(w.dials[1]!.version, 2, "nothing early this once");
    assert.equal((w.dials[1]!.heard[0]!.have as { core: number }).core, held + 7);
    assert.equal(engine.welcomes, 1, "the first welcome was not taken");
  } finally {
    await close();
  }
});

// ------------------------------------------------------------------ many ways

/** Two relays to one hub, the first of them the way that answered last. */
async function race(t: TestContext, fastWait: number) {
  const w = await world(t, { relay: "carries", hub: "reads" });
  const route = relayRoute(RELAY, w.hubKey);
  const won: LastRoute[] = [];
  const lines: Array<[string, boolean]> = [];
  const m = new MultiLine({
    primary: { url: route.url, relay: w.target },
    routes: [relayRoute("https://second.test", w.hubKey)],
    lastRoute: { id: route.id, kind: "relay", url: route.url, hubKey: null, at: 1, relay: { ...w.hint(), region: "me", at: 1 } },
    fastWait,
    early: () => [HELLO],
    relaySocket: (target, _options, line) => {
      lines.push([target.relayUrl, Boolean(line?.early)]);
      return relaySocket(target, {}, line);
    },
    won: (r) => won.push(r),
  });
  t.after(() => m.stop());
  const ws = new (m.socketClass())("x") as WebSocket & { saidEarly: unknown };
  await new Promise((done) => (ws.onopen = done));
  return { ...w, m, ws, won, lines, route };
}

test("only the first way of a race may say anything early", async (t) => {
  const { lines, ws } = await race(t, 0);
  assert.deepEqual(lines, [[RELAY, true], ["https://second.test", false]]);
  ws.close();
});

test("what the device kept of a relay is gone by, and what the relay says since is kept", async (t) => {
  const { m, ws, won, route, ...w } = await race(t, 5_000);
  const { dials, target } = w;
  assert.equal(dials.length, 1);
  assert.match(dials[0]!.url, /^wss:\/\/relay\.test\/.*\?r=me$/);
  assert.ok(ws.saidEarly);
  await until(() => won.at(-1)?.relay?.region === "weur", 5_000, "what the relay said since, kept");
  assert.partialDeepStrictEqual(won.at(-1), { id: route.id, relay: { region: "weur", hello: true, early: { id: w.given().id } } });
  const before = won.length;
  m.stop();
  hubGaveEarlyKey(target, undefined);
  assert.equal(won.length, before, "a line stopped keeps nothing more");
  ws.close();
});

test("whoever watches is told of a change, and of nothing else", async (t) => {
  const w = await world(t, { relay: "carries", hub: "reads" });
  let told = 0;
  const stop = watchRelayHints(() => told++);
  hubGaveEarlyKey(w.target, undefined);
  assert.equal(told, 0, "a hub that never gave one");
  hubGaveEarlyKey(w.target, w.given());
  hubGaveEarlyKey(w.target, w.given());
  assert.equal(told, 1);
  hubGaveEarlyKey(w.target, { id: "no", key: "key", ttl_ms: 1 });
  assert.deepEqual([told, relayHint(w.target)!.early], [2, undefined]);
  stop();
  hubGaveEarlyKey(w.target, w.given());
  assert.equal(told, 2);
});

test("a key is taken only from a line on which its hub proved itself", async (t) => {
  const w = await greeting(t);
  // Over a plain way: the welcome names a key, and whoever answers there could be anyone.
  const sealed = globalThis.WebSocket;
  const plain = await startLocal({ url: "wss://somewhere.test/", token: "tok", relay: w.target, socket: plainTo(welcome(w.given())), ...quick });
  await until(() => plain.engine.welcomes === 1, 5_000, "welcomed there");
  assert.equal(relayHint(w.target), null);
  await plain.close();
  assert.equal(globalThis.WebSocket, sealed);
  // Straight to the hub, end to end: good for its relay.
  const Straight = e2eSocket(w.hubKey);
  const direct = await startLocal({ url: "wss://lan.test/e2e", token: "tok", relay: w.target, socket: Straight, ...quick });
  await until(() => relayHint(w.target)?.early !== undefined, 5_000, "the key");
  await direct.close();
  forgetRelayHints();
  // End to end to another hub: not this one's.
  const other = await startLocal({ url: "wss://lan.test/e2e", token: "tok", relay: { ...w.target, hubKey: "A".repeat(43) }, socket: Straight, ...quick });
  await until(() => other.engine.welcomes === 1, 5_000, "welcomed there");
  assert.equal(relayHint({ ...w.target, hubKey: "A".repeat(43) }), null);
  await other.close();
});

/** A plain WebSocket class whose far end answers a hello with `frame`. */
function plainTo(frame: object): typeof WebSocket {
  return class {
    readyState = 0;
    bufferedAmount = 0;
    onopen: ((e: unknown) => void) | null = null;
    onmessage: ((e: unknown) => void) | null = null;
    onclose: ((e: unknown) => void) | null = null;
    constructor() {
      setTimeout(() => {
        this.readyState = 1;
        this.onopen?.({ type: "open" });
      }, 1);
    }
    send(data: Uint8Array) {
      if (unpacked(new Uint8Array(data)).t === "hello") setTimeout(() => this.onmessage?.({ type: "message", data: packed(frame).buffer }), 1);
    }
    close() {
      this.readyState = 3;
    }
  } as unknown as typeof WebSocket;
}

test("a hub that starts again, or lets its key go, loses no line and no hello of a device's", async (t) => {
  const w = await greeting(t);
  const { pill, engine, close } = await startLocal({ url: `${RELAY}/pair/hub`, token: "tok", relay: w.target, ...quick });
  try {
    await until(() => pill.status.caughtUp && relayHint(w.target)?.hello === true && relayHint(w.target)?.early !== undefined, 5_000, "what the relay and the hub take");
    // The key turns while the line is up: nothing of the line's changes, and nothing is said of it.
    await w.turn();
    engine.handle({ op: "view", project: OTHER } as never);
    await until(() => w.dials[0]!.heard.some((f) => f.t === "view"), 5_000, "the line, as ever");
    assert.deepEqual([w.dials.length, engine.welcomes, w.dials[0]!.closed], [1, 1, false]);
    for (const [version, early] of [[3, 0], [3, 1]] as const) {
      w.dials.at(-1)!.shut(1006);
      const welcomes = engine.welcomes;
      await until(() => engine.welcomes === welcomes + 1 && pill.status.caughtUp, 5_000, "back");
      const dial = w.dials.at(-1)!;
      assert.deepEqual([dial.version, dial.early], [version, early]);
      assert.equal(dial.heard.filter((f) => f.t === "hello").length, 1);
    }
    assert.equal(w.dials.length, 3, "one dial each time");
  } finally {
    await close();
  }
});

test("with a hub from before all this, every line is as it was", async (t) => {
  const w = await world(t, { relay: "carries", hub: "older" }, greets(() => undefined));
  const { pill, engine, close } = await startLocal({ url: `${RELAY}/pair/hub`, token: "tok", relay: w.target, ...quick });
  try {
    for (let n = 1; n <= 3; n++) {
      await until(() => engine.welcomes === n && pill.status.caughtUp, 5_000, "welcomed");
      if (n < 3) w.dials.at(-1)!.shut(1006);
    }
    assert.deepEqual(w.dials.map((d) => d.version), [2, 2, 2]);
    assert.equal(relayHint(w.target)!.early, undefined);
  } finally {
    await close();
  }
});

test("a browser that proves which device it is says nothing early, and its token goes nowhere", async (t) => {
  const w = await greeting(t);
  rememberRelayHint(w.target, w.hint());
  // Nothing it can sign in with is left: its hello says so, once the line is open.
  const auth = { id: "a", bind: "b", device: "dev_1" } as never;
  const { engine, close } = await startLocal({ url: `${RELAY}/pair/hub`, token: "tok", auth, relay: w.target, ...quick });
  try {
    await until(() => engine.welcomes === 1, 5_000, "welcomed");
    assert.deepEqual([w.dials[0]!.version, w.dials[0]!.offered.length], [2, 2], "in the upgrade all the same");
    assert.equal(w.dials[0]!.heard[0]!.token, "");
  } finally {
    await close();
  }
});
