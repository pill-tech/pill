// The pill.link relay from the client's side: the vendored tunnel client
// against the vectors the Rust side is pinned to, pairing links of both
// kinds, the WebSocket-shaped line through a relay, and then the real thing:
// the relay's own program (`pill-link`) and the real hub, a screen pairing
// and its engine working through them end to end.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import type { ChildProcess } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

import { HubKeyMismatchError, Initiator, KIND_CLOSE, MAGIC, Sealer, TunnelError, base64urlDecode, base64urlEncode, concat, hubIdFromKey } from "../src/pill_link/tunnel.js";
import { pairRelay } from "../src/client.js";
import { Line } from "../src/line.js";
import type { LineState } from "../src/line.js";
import { startLocal } from "../src/local.js";
import { E2E_KEY_MISMATCH, PairLinkError, RELAY_DIAL_MOST, RELAY_MAX_MESSAGE, RELAY_MAX_QUEUED, closeOf, connectionOf, e2eSocket, parsePairLink, relayHint, relayLineUrl, relaySocket } from "../src/relay.js";
import type { RelayPairLink } from "../src/relay.js";
import { PILL, until } from "./hub.js";
import { RealHub } from "./real.js";

const VECTORS = resolve(PILL, "vendor/pill-link/web/test/vectors.json");
const RELAY = resolve(PILL, "target/release/pill-link");

interface Frame {
  kind: number;
  data: string;
  sealed: string;
}
const v = JSON.parse(readFileSync(VECTORS, "utf8")) as {
  hub_key: string;
  hub_id: string;
  client_ephemeral_secret: string;
  hello: string;
  reply: string;
  session_id: string;
  client_to_hub: Frame[];
  hub_to_client: Frame[];
};
const b = base64urlDecode;

test("the vendored tunnel client matches the Rust side byte for byte", async () => {
  assert.equal(await hubIdFromKey(v.hub_key), v.hub_id);
  const initiator = await Initiator.create(v.hub_key, b(v.client_ephemeral_secret));
  assert.equal(base64urlEncode(initiator.hello()), v.hello);
  const session = await initiator.finish(b(v.reply));
  assert.equal(base64urlEncode(session.sessionId), v.session_id);
  for (const frame of v.client_to_hub) assert.equal(base64urlEncode(session.sealer.seal(frame.kind, b(frame.data))), frame.sealed);
  for (const frame of v.hub_to_client) {
    const opened = session.opener.open(b(frame.sealed));
    assert.equal(opened.kind, frame.kind);
    assert.deepEqual(opened.data, b(frame.data));
  }
  // A reply changed by one byte is refused.
  const tampered = b(v.reply);
  tampered[60] = (tampered[60] ?? 0) ^ 1;
  // By type, not by its words: a host posing as the hub is told from a way that did not answer.
  await assert.rejects((await Initiator.create(v.hub_key, b(v.client_ephemeral_secret))).finish(tampered), (e: unknown) => {
    assert.ok(e instanceof HubKeyMismatchError && e instanceof TunnelError);
    assert.equal(e.code, 4001);
    return true;
  });
  // A reply not even shaped as one is not a key mismatch.
  await assert.rejects((await Initiator.create(v.hub_key, b(v.client_ephemeral_secret))).finish(b(v.reply).subarray(1)), (e: unknown) => {
    assert.ok(e instanceof TunnelError && !(e instanceof HubKeyMismatchError));
    return true;
  });
});

test("pairing links of both kinds are read, and a relay link names the hub its key belongs to", async () => {
  // Direct: the hub's address and its `hpk_` key, as today.
  const direct = await parsePairLink("https://mbp.tail1234.ts.net/#k=hpk_0123456789abcdef0123&t=pd_abc");
  assert.deepEqual(direct, {
    mode: "direct",
    hubUrl: "https://mbp.tail1234.ts.net",
    feedUrl: "wss://mbp.tail1234.ts.net/",
    hubKey: "hpk_0123456789abcdef0123",
    token: "pd_abc",
  });
  assert.deepEqual(connectionOf(direct), { mode: "direct", url: "wss://mbp.tail1234.ts.net/" });
  const local = await parsePairLink("http://127.0.0.1:7420/pair#k=hpk_0123456789abcdef0123&t=pd_x");
  assert.equal(local.mode === "direct" && local.feedUrl, "ws://127.0.0.1:7420/");
  // Plain http only to this machine or a Tailscale address (WireGuard carries it encrypted): the token would cross the
  // network unencrypted otherwise.
  for (const ok of ["http://localhost:7420/", "http://[::1]:7420/", "http://127.9.8.7/", "http://100.64.0.7/", "http://100.64.0.10:7420/", "http://[fd7a:115c:a1e0::1]:7420/"]) {
    const read = await parsePairLink(`${ok}#k=hpk_0123456789abcdef0123&t=pd_x`);
    assert.equal(read.mode, "direct", ok);
  }
  const tailnet = await parsePairLink("http://100.64.0.10:7420/#k=hpk_0123456789abcdef0123&t=pd_x");
  assert.equal(tailnet.mode === "direct" && tailnet.feedUrl, "ws://100.64.0.10:7420/");
  // Nor a `*.localhost` name, or `localhost.`: where those go is the resolver's to say, in a browser too.
  for (const far of ["http://hub.example.com/", "http://192.168.1.20:7420/", "http://100.63.255.255/", "http://100.128.0.1/", "http://[fd7a:115c:a1e1::1]/", "http://[fd00::1]/", "http://127.0.0.1.evil.example/", "http://hub.localhost:7420/", "http://localhost.:7420/"]) {
    await assert.rejects(parsePairLink(`${far}#k=hpk_0123456789abcdef0123&t=pd_x`), /plain http/, far);
  }

  // Through the relay: the relay, the hub's id and its Ed25519 key.
  const relay = await parsePairLink(`https://pill.link/pair/${v.hub_id}#k=${v.hub_key}&t=pd_abc`);
  assert.deepEqual(relay, { mode: "relay", relayUrl: "https://pill.link", hubId: v.hub_id, hubKey: v.hub_key, token: "pd_abc" });
  assert.deepEqual(connectionOf(relay), { mode: "relay", relayUrl: "https://pill.link", hubId: v.hub_id, hubKey: v.hub_key });
  const own = await parsePairLink(`https://relay.example.com:8443/pair/${v.hub_id}/#k=${v.hub_key}&t=pd_abc`);
  assert.equal(own.mode === "relay" && own.relayUrl, "https://relay.example.com:8443");

  for (const bad of [
    "https://hub.example.com/",
    "https://hub.example.com/#t=pd_abc",
    "https://hub.example.com/#k=hpk_0123",
    "ftp://hub.example.com/#k=hpk_0123&t=pd_abc",
    "https://me:pw@hub.example.com/#k=hpk_0123&t=pd_abc",
    // A key of another hub than the path names: refused before the token is sent.
    `https://pill.link/pair/${"a".repeat(32)}#k=${v.hub_key}&t=pd_abc`,
    `https://pill.link/pair/${v.hub_id}#k=${v.hub_key}`,
    `https://pill.link/repair/${v.hub_id}#k=${v.hub_key}&t=pd_abc`,
    `https://pill.link/pair/${v.hub_id}/x#k=${v.hub_key}&t=pd_abc`,
    `https://pill.link/${v.hub_id}#k=${v.hub_key}&t=pd_abc`,
  ]) {
    await assert.rejects(parsePairLink(bad), PairLinkError, bad);
  }
});

test("a hub's close code comes back out of the reason it closed a stream with", () => {
  assert.deepEqual(closeOf("4001 the device is not paired"), { code: 4001, reason: "the device is not paired" });
  assert.deepEqual(closeOf("4001"), { code: 4001, reason: "" });
  assert.deepEqual(closeOf("1001 the hub is stopping"), { code: 1001, reason: "the hub is stopping" });
  assert.deepEqual(closeOf(""), { code: 1000, reason: "" });
  assert.deepEqual(closeOf("paired"), { code: 1000, reason: "paired" });
  // Not a code a close carries, or not a code at all: a plain close.
  assert.deepEqual(closeOf("1000 bye"), { code: 1000, reason: "1000 bye" });
  assert.deepEqual(closeOf("1006 x"), { code: 1000, reason: "1006 x" });
  assert.deepEqual(closeOf("40011 x"), { code: 1000, reason: "40011 x" });
  assert.deepEqual(closeOf("5000 x"), { code: 1000, reason: "5000 x" });
  // A line through the relay takes as large a message as the feed does, and is dialled for longer.
  assert.equal(RELAY_MAX_MESSAGE, 36 * 1024 * 1024);
  assert.ok(RELAY_MAX_QUEUED >= RELAY_MAX_MESSAGE);
  assert.ok(RELAY_DIAL_MOST >= 30_000);
});

async function freePort(): Promise<number> {
  return new Promise((done, fail) => {
    const server = createServer();
    server.once("error", fail);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      server.close(() => done(port));
    });
  });
}

test("a line through a relay that is not there closes like a socket, and dials again", async () => {
  const port = await freePort();
  const target = { relayUrl: `http://127.0.0.1:${port}`, hubKey: v.hub_key };
  const Socket = relaySocket(target, { handshakeTimeoutMs: 2_000 });
  const socket = new Socket(relayLineUrl(target));
  assert.equal(socket.readyState, 0);
  const closed = await new Promise<CloseEvent>((done) => (socket.onclose = done));
  assert.equal(socket.readyState, 3);
  assert.ok(closed.code >= 1000, String(closed.code));
  assert.throws(() => socket.send(new Uint8Array([1])));

  const states: LineState[] = [];
  const line = new Line({ url: relayLineUrl(target), socket: Socket, greet: () => [], frame: () => {}, state: (s) => states.push(s), waitFirst: 20, waitMost: 50, dialMost: 1_000 });
  line.dial();
  await until(() => states.filter((s) => s === "dialling").length >= 2, 10_000, "the line dialling the relay again");
  line.stop("done");
  assert.equal(line.state, "stopped");
});

/** The relay's own program, on loopback. */
class Relay {
  private constructor(
    readonly url: string,
    private child: ChildProcess,
  ) {}

  static async start(): Promise<Relay> {
    assert.ok(existsSync(RELAY), `${RELAY}: built by \`npm run stand-in\``);
    const port = await freePort();
    const env: NodeJS.ProcessEnv = {};
    for (const [name, value] of Object.entries(process.env)) if (!name.startsWith("PILL_")) env[name] = value;
    const child = spawn(RELAY, [], { env: { ...env, PILL_LINK_LISTEN: `127.0.0.1:${port}`, RUST_LOG: "warn" }, stdio: ["ignore", "ignore", "pipe"] });
    let log = "";
    child.stderr!.on("data", (d) => (log += String(d)));
    const relay = new Relay(`http://127.0.0.1:${port}`, child);
    try {
      await until(async () => (await relay.health().catch(() => null)) !== null, 15_000, "the relay listening");
    } catch (e) {
      child.kill("SIGKILL");
      throw new Error(`${(e as Error).message}\n${log.slice(-2000)}`);
    }
    return relay;
  }

  async health(): Promise<{ hubs: number; tunnels: number }> {
    const res = await fetch(`${this.url}/healthz`);
    return (await res.json()) as { hubs: number; tunnels: number };
  }

  stop() {
    this.child.kill("SIGTERM");
  }
}

const quick = { waitFirst: 20, waitMost: 200, dialMost: 5_000 };

test("through the real relay and the real hub: a screen pairs, its engine catches up and a command is confirmed, end to end", async () => {
  const relay = await Relay.start();
  const dir = await mkdtemp(join(tmpdir(), "pill-relay-"));
  const hub = await RealHub.start(dir, { PILL_HUB_TAILSCALE_URL: "off" });
  try {
    // Off by default: the hub dials no relay.
    assert.equal((await relay.health()).hubs, 0);
    hub.cmd("workspace.set_connection", { relay_url: relay.url, relay: true });
    await until(async () => (await relay.health()).hubs === 1, 15_000, "the hub connecting to the relay");

    const made = hub.cmd("device.pair_link", { via: "relay" }).result.output as { url: string; hub_key: string; token: string };
    const link = await parsePairLink(made.url);
    assert.equal(link.mode, "relay");
    const through = link as RelayPairLink;
    assert.equal(through.relayUrl, relay.url);
    assert.equal(through.hubKey, made.hub_key);
    assert.equal(through.hubKey.length, 43);

    // Pairs over an end-to-end stream; a signed-in member approves it.
    const approvals: string[] = [];
    const paired = await pairRelay(through, "A phone", 15_000, {
      os: "Android 17",
      onWaiting: ({ request }) => {
        approvals.push(request);
        hub.cmd("device.approve_pairing", { request });
      },
    });
    assert.equal(approvals.length, 1);
    assert.equal(paired.hub_key, through.hubKey, "told back the key its link named");
    assert.deepEqual(paired.connection, { mode: "relay", relayUrl: relay.url, hubId: through.hubId, hubKey: through.hubKey });
    // The same link again is refused through the relay as anywhere.
    await assert.rejects(pairRelay(through, "Another"), /expired or was used/);

    // The engine, through the relay: caught up, and a command confirmed.
    const { pill, engine, close } = await startLocal({ url: relayLineUrl(paired.connection), token: paired.token, relay: paired.connection, ...quick });
    try {
      await until(() => pill.status.caughtUp && pill.status.line === "open", 20_000, "the engine caught up through the relay");
      assert.equal(pill.status.device, paired.device);
      const answer = await pill.send("workspace.set_connection", { prefer_tailnet: false }).answer;
      assert.equal(answer.ok, true, JSON.stringify(answer));
      const ws = hub.rows("workspace")[0] as { connection: { prefer_tailnet: boolean } };
      assert.equal(ws.connection.prefer_tailnet, false);

      // What the relay and the hub said they take shortens the next dial: the hello in the upgrade, the line's own
      // inside it, sealed to the key the hub's welcome gave, and read there.
      await until(() => relayHint(paired.connection)?.hello === true && relayHint(paired.connection)?.early !== undefined, 5_000, "what the relay and the hub take");
      const { line } = engine as unknown as { line: Line };
      line.restart("dialled again");
      await until(() => engine.welcomes === 2 && pill.status.caughtUp, 15_000, "caught up again");
      assert.ok((line.socket as unknown as { saidEarly: unknown }).saidEarly, "said early");
      assert.equal(relayHint(paired.connection)!.early!.refused, undefined, "and read");
      assert.equal((await pill.send("workspace.set_connection", { prefer_tailnet: false }).answer).ok, true);

      // A device revoked through the relay is signed out by the close code
      // alone (4001, carried in the stream's close), never dialled again: a
      // line that reads no frame at all (so no `bye`) still stops.
      const second = await pairRelay(await parsePairLink((hub.cmd("device.pair_link", { via: "relay" }).result.output as { url: string }).url) as RelayPairLink, "A tablet", 15_000, {
        onWaiting: ({ request }) => hub.cmd("device.approve_pairing", { request }),
      });
      const states: LineState[] = [];
      let frames = 0;
      let signedOut: string | null = null;
      const revoked = new Line({
        url: relayLineUrl(second.connection),
        socket: relaySocket(second.connection),
        greet: () => [{ t: "hello", token: second.token } as never],
        frame: () => {
          frames++;
        },
        state: (s) => states.push(s),
        signedOut: (reason) => (signedOut = reason),
        ...quick,
      });
      revoked.dial();
      await until(() => revoked.state === "open" && frames > 0, 15_000, "the second device welcomed through the relay");
      hub.cmd("device.revoke", { device: second.device });
      await until(() => signedOut !== null, 15_000, "the revoked device signed out through the relay");
      const dials = states.filter((s) => s === "dialling").length;
      await new Promise((done) => setTimeout(done, 1_000));
      assert.equal(states.filter((s) => s === "dialling").length, dials, "a revoked device does not dial again");
      revoked.stop("done");

      // The owner turns the relay off: the hub lets go of it, and the line drops.
      hub.cmd("workspace.set_connection", { relay: false });
      await until(async () => (await relay.health()).hubs === 0, 15_000, "the hub letting go of the relay");
      await until(() => pill.status.line !== "open", 15_000, "the line through the relay dropping");
    } finally {
      await close();
    }
  } finally {
    await hub.stop();
    relay.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

// ------------------------------------------- what a close outside the seal may say

const text = new TextEncoder();

async function hkdf(ikm: Uint8Array, salt: Uint8Array, info: string, bytes: number): Promise<Uint8Array> {
  const key = await crypto.subtle.importKey("raw", ikm as BufferSource, "HKDF", false, ["deriveBits"]);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: salt as BufferSource, info: text.encode(info) }, key, bytes * 8));
}

/** A hub made up here, with an Ed25519 key of its own: its key, and its answer to a hello (the reply, and its sealer after). */
async function madeUpHub() {
  const pair = (await crypto.subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"])) as CryptoKeyPair;
  const pub = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
  const answer = async (hello: Uint8Array) => {
    const client = hello.slice(5, 37);
    const eph = (await crypto.subtle.generateKey({ name: "X25519" }, true, ["deriveBits"])) as CryptoKeyPair;
    const ephPub = new Uint8Array(await crypto.subtle.exportKey("raw", eph.publicKey));
    const th = new Uint8Array(await crypto.subtle.digest("SHA-256", concat(text.encode("pill-link/v1/e2e-transcript"), pub, client, ephPub) as BufferSource));
    const sig = new Uint8Array(await crypto.subtle.sign({ name: "Ed25519" }, pair.privateKey, concat(text.encode("pill-link/v1/e2e-signature"), th) as BufferSource));
    const peer = await crypto.subtle.importKey("raw", client as BufferSource, { name: "X25519" }, false, []);
    const shared = new Uint8Array(await crypto.subtle.deriveBits({ name: "X25519", public: peer }, eph.privateKey, 256));
    return { reply: concat(MAGIC, new Uint8Array([2]), ephPub, sig), sealer: new Sealer(await hkdf(shared, th, "pill-link/v1 h2c", 32)) };
  };
  return { hubKey: base64urlEncode(pub), answer };
}

/** The socket under a tunnel, made up here: it opens (or is closed at once with `refuse`), and hands each message sent on it to `heard`. */
interface Wire {
  readyState: number;
  deliver(bytes: Uint8Array): void;
  /** Its far end closes it, outside any seal. */
  shut(code: number, reason: string): void;
}

function wires(heard: (wire: Wire, data: Uint8Array) => void | Promise<void>, refuse?: number): typeof WebSocket {
  class Made implements Wire {
    readyState = 0;
    binaryType = "arraybuffer";
    onopen: ((e: unknown) => void) | null = null;
    onmessage: ((e: unknown) => void) | null = null;
    onclose: ((e: unknown) => void) | null = null;
    onerror: ((e: unknown) => void) | null = null;
    constructor(readonly url: string) {
      setTimeout(() => {
        if (refuse !== undefined) return this.shut(refuse, "refused");
        this.readyState = 1;
        this.onopen?.({ type: "open" });
      }, 1);
    }
    send(data: Uint8Array) {
      void heard(this, new Uint8Array(data));
    }
    close(code = 1000, reason = "") {
      if (this.readyState >= 2) return;
      this.readyState = 3;
      setTimeout(() => this.onclose?.({ type: "close", code, reason }), 0);
    }
    deliver(bytes: Uint8Array) {
      this.onmessage?.({ type: "message", data: bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) });
    }
    shut(code: number, reason: string) {
      if (this.readyState === 3) return;
      this.readyState = 3;
      this.onclose?.({ type: "close", code, reason });
    }
  }
  return Made as unknown as typeof WebSocket;
}

/** Dials a line straight to the hub with `hubKey` over `Wire`s: whether it opened, and the code it closed with. */
async function dialE2e(hubKey: string, WebSocket: typeof globalThis.WebSocket, afterOpen?: () => void): Promise<{ opened: boolean; code: number }> {
  const Socket = e2eSocket(hubKey, { WebSocket, handshakeTimeoutMs: 3_000 });
  const socket = new Socket("ws://hub.test:7420/e2e");
  let opened = false;
  return await new Promise((done) => {
    socket.onopen = () => {
      opened = true;
      afterOpen?.();
    };
    socket.onclose = (event: CloseEvent) => done({ opened, code: event.code });
  });
}

test("a hub that cannot prove its key closes the line as a mismatch (4403), never as a device signed out (4001)", async () => {
  const hub = await madeUpHub();
  const tampered = wires(async (wire, hello) => {
    const { reply } = await hub.answer(hello);
    reply[60] = (reply[60] ?? 0) ^ 1;
    wire.deliver(reply);
  });
  const said = await dialE2e(hub.hubKey, tampered);
  assert.deepEqual(said, { opened: false, code: E2E_KEY_MISMATCH });
  // Another hub's answer, for the key this side holds: the same.
  const other = await madeUpHub();
  const impostor = wires(async (wire, hello) => wire.deliver((await other.answer(hello)).reply));
  assert.deepEqual(await dialE2e(hub.hubKey, impostor), { opened: false, code: E2E_KEY_MISMATCH });
});

test("a plain 4001 close outside the seal never signs the device out: before, during or after the handshake it is 1006", async () => {
  const hub = await madeUpHub();
  // Refused before it opened (the relay, or anything on the path).
  assert.deepEqual(await dialE2e(hub.hubKey, wires(() => {}, 4001)), { opened: false, code: 1006 });
  // Closed in place of the handshake's reply.
  assert.deepEqual(await dialE2e(hub.hubKey, wires((wire) => wire.shut(4001, "the device is not paired"))), { opened: false, code: 1006 });
  // Closed once the line is open: the outer close is not the hub's word.
  let open: Wire | null = null;
  const after = wires(async (wire, data) => {
    if (open) return; // the hello only
    open = wire;
    wire.deliver((await hub.answer(data)).reply);
  });
  assert.deepEqual(await dialE2e(hub.hubKey, after, () => setTimeout(() => open!.shut(4001, "the device is not paired"), 5)), { opened: true, code: 1006 });
  // The hub's own word, inside the seal, still says it: 4001.
  let sealer: Sealer | null = null;
  let wired: Wire | null = null;
  const sealed = wires(async (wire, data) => {
    if (sealer) return;
    const answered = await hub.answer(data);
    sealer = answered.sealer;
    wired = wire;
    wire.deliver(answered.reply);
  });
  const said = await dialE2e(hub.hubKey, sealed, () =>
    setTimeout(() => wired!.deliver(sealer!.seal(KIND_CLOSE, text.encode("4001 the device is not paired"))), 5),
  );
  assert.deepEqual(said, { opened: true, code: 4001 });
});
