// A slow link (an aeroplane's or a boat's satellite WiFi: a second for a
// round trip, stalls, drops) is measured, given time, and told to the hub.
// `Line` times its own pings and its hello, and waits longer for a slow line
// before it takes it for dead; `MultiLine` gives a slow relay a longer start
// and tries better ways less often; `Engine` says so (`Status.slowLink`) with
// no flapping, and tells only a hub that knows what to do with it.
//
// The clock is node's mock, as in `resume-instant-sync.test.ts`.

import { test } from "node:test";
import type { TestContext } from "node:test";
import assert from "node:assert/strict";

import { DEAD_AFTER, DEAD_AFTER_MOST, Line, PROBE_WAIT_MOST } from "../src/line.js";
import type { LineOptions } from "../src/line.js";
import { NoDisk } from "../src/disk.js";
import { Engine } from "../src/engine.js";
import type { EngineOptions } from "../src/engine.js";
import { CUA_FRAME_DEFERRAL, FEATURES, LIVE_SCREENS_RECEIVED_MOST, LIVE_SCREEN_THREADS_MOST, SLOW_LINK_TUNING, VERSION } from "../src/frames.js";
import { MultiLine } from "../src/multiline.js";
import type { MultiLineOptions } from "../src/multiline.js";
import type { Port } from "../src/client.js";
import { Pill } from "../src/client.js";
import type { LowBandwidth, Status, ToPage } from "../src/protocol.js";
import { RECEIPT_FROM } from "../src/pace.js";
import { RELAY_DIAL_MOST } from "../src/relay.js";
import { directRoute, relayRoute } from "../src/routes.js";
import type { LastRoute } from "../src/routes.js";

type Said = { t: string; n?: number; low_bandwidth?: boolean; defer_live_screens?: boolean; live_screen_threads?: string[]; live_screens_received?: object[]; thread?: string; features?: string[] };

interface Fake {
  url: string;
  readyState: number;
  sent: Said[];
  onclose: ((e: unknown) => void) | null;
  open(): void;
  hear(frame: object): void;
}

/** Made-up WebSockets that open and hear only when told: every one made is kept. */
function sockets() {
  const made: Fake[] = [];
  class Made implements Fake {
    static readonly OPEN = 1;
    readyState = 0;
    bufferedAmount = 0;
    binaryType = "arraybuffer";
    sent: Said[] = [];
    onopen: ((e: unknown) => void) | null = null;
    onmessage: ((e: unknown) => void) | null = null;
    onclose: ((e: unknown) => void) | null = null;
    onerror: ((e: unknown) => void) | null = null;
    constructor(readonly url: string) {
      made.push(this);
    }
    send(data: Uint8Array) {
      this.sent.push(JSON.parse(new TextDecoder().decode(data.subarray(2))) as Said);
    }
    close() {
      this.readyState = 3;
    }
    open() {
      this.readyState = 1;
      this.onopen?.({ type: "open" });
    }
    hear(frame: object) {
      const body = new TextEncoder().encode(JSON.stringify(frame));
      const bytes = new Uint8Array(body.length + 2);
      bytes[0] = VERSION;
      bytes.set(body, 2);
      this.onmessage?.({ data: bytes.buffer });
    }
  }
  return { made, Socket: Made as unknown as typeof WebSocket };
}

const mock = (t: TestContext) => t.mock.timers.enable({ apis: ["setTimeout", "setInterval", "Date"], now: 1_000_000 });
/** Moves the clock `ms` on, a second at a time at most, as a page that runs does: the keepalive never takes it for frozen. */
function pass(t: TestContext, ms: number) {
  for (let left = ms; left > 0; left -= 1_000) t.mock.timers.tick(Math.min(1_000, left));
}

const welcome = (features: string[] = []) => ({ t: "welcome", member: "mem_01JD0000000000000000000011", rev: 1, batch_ms: 100, screenful: 400, warm_most: 64, version: 1, features });

/** A line open on a made-up socket, its hello said and not answered yet. */
function openLine(t: TestContext, extra: Partial<LineOptions> = {}) {
  mock(t);
  const { made, Socket } = sockets();
  const samples: number[] = [];
  const line: Line = new Line({
    url: "ws://hub/",
    socket: Socket,
    greet: () => [{ t: "hello", token: "t" }],
    frame: (frame) => {
      if (frame.t === "welcome") line.welcomed();
    },
    rtt: (ms) => samples.push(ms),
    dialMost: RELAY_DIAL_MOST,
    ...extra,
  });
  line.dial();
  made[0]!.open();
  t.after(() => line.stop("done"));
  /** The next ping is asked for, and answered `ms` after it went. */
  const roundTrip = (ms: number) => {
    line.measureEvery = 1;
    const ws = made.at(-1)!;
    const before = ws.sent.length;
    while (ws.sent.length === before) t.mock.timers.tick(500);
    line.measureEvery = 0;
    pass(t, ms);
    ws.hear({ t: "pong", n: ws.sent.at(-1)!.n });
  };
  return { line, made, samples, roundTrip };
}

test("round trips are smoothed as RFC 6298 has it: the hello's first, then each ping's own pong", (t) => {
  const { line, made, samples, roundTrip } = openLine(t);
  assert.deepEqual([line.srttMs, line.rttVarMs, line.rttMs], [null, null, null], "nothing measured yet");
  pass(t, 800);
  made[0]!.hear(welcome());
  assert.deepEqual([line.srttMs, line.rttVarMs, line.rttMs], [800, 400, 800]);
  roundTrip(1_600);
  assert.equal(line.rttVarMs, 0.75 * 400 + 0.25 * 800);
  assert.equal(line.srttMs, 0.875 * 800 + 0.125 * 1_600);
  assert.deepEqual(samples, [800, 1_600]);
  // One that answers nothing this line asked, an old one again, and a read receipt's (`pace.ts`): none is its to time.
  const last = made[0]!.sent.at(-1)!.n!;
  line.send({ t: "ping", n: RECEIPT_FROM });
  pass(t, 3_000);
  for (const n of [last, last + 7, RECEIPT_FROM]) made[0]!.hear({ t: "pong", n });
  made[0]!.hear(welcome());
  assert.deepEqual(samples, [800, 1_600]);
});

test("a ping the page slept through says nothing of the line; a new line's first round trip starts the figures afresh", (t) => {
  const { line, made, samples } = openLine(t);
  pass(t, 100);
  made[0]!.hear(welcome());
  line.measureEvery = 1;
  pass(t, 3_000);
  const n = made[0]!.sent.at(-1)!.n;
  assert.equal(made[0]!.sent.at(-1)!.t, "ping");
  t.mock.timers.setTime(Date.now() + 60_000);
  made[0]!.hear({ t: "pong", n });
  assert.deepEqual(samples, [100]);
  // It drops, and is dialled again: the figures stand until the next is welcomed, and are not the open line's.
  line.restart("a drop");
  pass(t, 2_000);
  made[1]!.open();
  assert.deepEqual([line.srttMs, line.rttMs], [100, null]);
  pass(t, 900);
  made[1]!.hear(welcome());
  assert.deepEqual([line.srttMs, line.rttVarMs, line.rttMs], [900, 450, 900]);
});

for (const asked of ["a ping", "the hello"] as const) {
  test(`${asked} answered before a sleep, its answer read only once the page's clock ran again, is not timed`, (t) => {
    const { line, made, samples } = openLine(t);
    const ws = made[0]!;
    pass(t, 100);
    if (asked === "a ping") {
      ws.hear(welcome());
      line.measureEvery = 1;
      pass(t, 3_000);
      line.measureEvery = 0;
    }
    const timed = asked === "a ping" ? [100] : [];
    const late = asked === "a ping" ? { t: "pong", n: ws.sent.at(-1)!.n } : welcome();
    // Put away for 20 s: the keepalive runs first, and checks the line; then what had come is read.
    t.mock.timers.setTime(Date.now() + 20_000);
    t.mock.timers.tick(2_500);
    const check = ws.sent.at(-1)!;
    assert.equal(check.t, "ping");
    assert.notEqual(check.n, (late as Said).n);
    ws.hear(late);
    assert.deepEqual(samples, timed);
    // The check's own answer is timed as any.
    pass(t, 80);
    ws.hear({ t: "pong", n: check.n });
    assert.deepEqual(samples, [...timed, 80]);
  });
}

test("the dead time grows from where round trips are slow, with no step", (t) => {
  const { line, made } = openLine(t);
  pass(t, 500);
  made[0]!.hear(welcome());
  assert.deepEqual([line.srttMs, line.deadAfter], [500, DEAD_AFTER]);
});

test("a check's wait and the dead time grow with the round trip, within bounds; told outright, they stand", (t) => {
  const { line, made, roundTrip } = openLine(t);
  assert.deepEqual([line.probeWait, line.deadAfter], [6_000, DEAD_AFTER]);
  pass(t, 100);
  made[0]!.hear(welcome());
  assert.deepEqual([line.probeWait, line.deadAfter], [6_000, DEAD_AFTER], "a quick line waits as it did");
  while (line.srttMs! < 1_000) roundTrip(2_000);
  assert.equal(line.probeWait, Math.min(PROBE_WAIT_MOST, Math.round(line.srttMs! * 4 + line.rttVarMs! * 2)));
  assert.ok(line.probeWait > 6_000);
  assert.equal(line.deadAfter, Math.round(DEAD_AFTER + (line.srttMs! - 500) * 60));
  for (let i = 0; i < 40; i++) roundTrip(5_000);
  assert.deepEqual([line.probeWait, line.deadAfter], [PROBE_WAIT_MOST, DEAD_AFTER_MOST]);
  for (const [told, probe, dead] of [[{ probeMost: 300 }, 300, DEAD_AFTER_MOST], [{ deadAfter: 60_000 }, PROBE_WAIT_MOST, 60_000]] as const) {
    Object.assign(line.opts, { probeMost: undefined, deadAfter: DEAD_AFTER }, told);
    assert.deepEqual([line.probeWait, line.deadAfter], [probe, dead]);
  }
});

test("a slow line silent past the usual dead time is kept, and one silent past its own is dropped", (t) => {
  const { line, made } = openLine(t, { pingAfter: 25_000 });
  pass(t, 1_000);
  made[0]!.hear(welcome());
  assert.equal(line.deadAfter, 75_000);
  pass(t, 60_000);
  assert.equal(line.state, "open", "45 s of silence is not the end of it");
  pass(t, 20_000);
  assert.notEqual(line.state, "open");
});

test("a line busy all along is measured as often as asked, one ping out at a time", (t) => {
  const { line, made } = openLine(t);
  pass(t, 50);
  made[0]!.hear(welcome());
  line.measureEvery = 15_000;
  const pings = () => made[0]!.sent.filter((f) => f.t === "ping");
  const busy = (s: number) => {
    for (let i = 0; i < s; i++) {
      pass(t, 1_000);
      made[0]!.hear({ t: "pong", n: 999 });
    }
  };
  busy(40);
  assert.equal(pings().length, 1, "none more until it is answered");
  made[0]!.hear({ t: "pong", n: pings()[0]!.n });
  busy(20);
  assert.equal(pings().length, 2);
});

test("a line moved to another way is not measured there until the hub welcomes it there", (t) => {
  const { line, made } = openLine(t);
  pass(t, 100);
  made[0]!.hear(welcome());
  const { Socket } = sockets();
  const better = new Socket("wss://better/") as unknown as Fake;
  better.readyState = 1;
  line.measureEvery = 1;
  assert.equal(line.swap(better as unknown as WebSocket), true);
  const said = () => better.sent.map((f) => f.t);
  pass(t, 10_000);
  assert.deepEqual(said(), ["hello"], "welcomed on the old one, not on this one");
  better.hear(welcome());
  pass(t, 3_000);
  assert.deepEqual(said(), ["hello", "ping"]);
});

// ---------------------------------------------------------------- the ways

const HUB_KEY = "hpk_0123456789abcdef0123";
const E2E = "A".repeat(43);
const TAIL = "wss://mbp.tail1234.ts.net/";
const RELAY = { relayUrl: "https://pill.link", hubKey: E2E };

/** A device paired through a relay that may also go over the tailnet; `at` says when each was dialled. */
function ways(t: TestContext, extra: Partial<MultiLineOptions> = {}) {
  mock(t);
  const relay = sockets();
  const direct = sockets();
  const won: LastRoute[] = [];
  const m = new MultiLine({
    primary: { url: "https://pill.link/pair/hub", relay: RELAY },
    routes: [directRoute("tailscale", TAIL)],
    pageSecure: false,
    hubKey: HUB_KEY,
    e2eKey: E2E,
    socket: direct.Socket,
    relaySocket: () => relay.Socket,
    fetchJson: async () => ({ hub_key: HUB_KEY }),
    upgradeSoon: 10 * 60_000,
    won: (r) => won.push(r),
    ...extra,
  });
  const line = new Line({ url: "https://pill.link/pair/hub", socket: m.socketClass(), greet: () => [], frame: () => {}, state: (s) => m.lineState(s), waitFirst: 100, waitMost: 100, dialMost: 120_000 });
  m.attach(line);
  t.after(() => {
    line.stop("done");
    m.stop();
  });
  return { m, line, relay: relay.made, direct: direct.made, won };
}

/** Lets promises made run, the clock standing. */
const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};
async function step(t: TestContext, ms: number) {
  for (let left = ms; left > 0; left -= 50) {
    t.mock.timers.tick(Math.min(50, left));
    await settle();
  }
}

const relayId = relayRoute(RELAY.relayUrl, RELAY.hubKey).id;
const lastRelay = (rttMs?: number): LastRoute => ({ id: relayId, kind: "relay", url: relayRoute(RELAY.relayUrl, RELAY.hubKey).url, hubKey: HUB_KEY, at: 1, ...(rttMs !== undefined ? { rttMs } : {}) });

for (const [what, rttMs, alone] of [["never measured slow", undefined, 400], ["quick", 200, 400], ["slow", 1_000, 1_500], ["as slow as can be", 9_000, 3_000]] as const) {
  test(`a relay that answered last, ${what}, is given ${alone} ms alone`, async (t) => {
    const { line, relay, direct } = ways(t, { lastRoute: lastRelay(rttMs) });
    line.dial();
    await step(t, alone - 50);
    assert.deepEqual([relay.length, direct.length], [1, 0], "the relay alone");
    await step(t, 100);
    assert.equal(direct.length, 1, "then the others beside it");
  });
}

test("a start told outright stands, however slow the relay", async (t) => {
  const { line, direct } = ways(t, { lastRoute: lastRelay(1_000), fastWait: 100 });
  line.dial();
  await step(t, 150);
  assert.equal(direct.length, 1);
});

test("a slow relay goes first again after a drop, but not once it drops again and again; its slowness is kept with it", async (t) => {
  const { m, line, relay, direct, won } = ways(t, { lastRoute: lastRelay() });
  line.dial();
  await settle();
  relay[0]!.open();
  await settle();
  assert.equal(line.state, "open");
  won.length = 0;
  m.sawRtt(250);
  assert.equal(won.length, 0, "a quick one is nothing to keep");
  m.sawRtt(900);
  m.sawRtt(1_000);
  assert.deepEqual(won.map((r) => r.rttMs), [900], "kept once it is slow, not each time it is measured");
  const drop = (ws: Fake) => {
    ws.readyState = 3;
    ws.onclose?.({ type: "close", code: 1006, reason: "gone" });
  };
  // Dropped once: first again, alone for one and a half round trips.
  drop(relay[0]!);
  await step(t, 1_300);
  assert.deepEqual([relay.length, direct.length], [2, 0]);
  relay[1]!.open();
  await settle();
  // Dropped again soon after: last, as any way that comes and goes.
  drop(relay[1]!);
  await step(t, 200);
  assert.deepEqual([relay.length, direct.length], [2, 1], "the other way goes first now");
});

test("better ways are tried a quarter as often while the line is on a slow relay", async (t) => {
  const { m, line, relay, direct } = ways(t, { lastRoute: lastRelay(), upgradeEvery: 10_000, upgradeWins: 99 });
  line.dial();
  await settle();
  relay[0]!.open();
  await settle();
  const tries = async (ms: number) => {
    const before = direct.length;
    for (let at = 0; at < ms; at += 1_000) {
      await step(t, 1_000);
      for (const ws of direct) if (ws.readyState === 0) ws.open();
      // The hub is there: the line is never silent long enough to be dropped.
      relay[0]!.hear({ t: "pong", n: 0 });
      await settle();
    }
    return direct.length - before;
  };
  assert.equal(await tries(40_500), 4);
  m.setSlow(true);
  assert.equal(await tries(80_500), 2);
  m.setSlow(false);
  assert.equal(await tries(40_500), 4);
});

test("a link that is slow no more has better ways tried soon, not only at the next try", async (t) => {
  const { m, line, relay, direct } = ways(t, { lastRoute: lastRelay(), upgradeEvery: 10 * 60_000, upgradeSoon: 1_000, upgradeWins: 1 });
  line.dial();
  await settle();
  relay[0]!.open();
  await settle();
  m.setSlow(true);
  await step(t, 5_000);
  // The try made as the line opened is over: one still under way would be the only one.
  for (const ws of direct) if (ws.readyState === 0) ws.open();
  await settle();
  const before = direct.length;
  m.setSlow(false);
  await step(t, 1_500);
  assert.equal(direct.length, before + 1);
});

// -------------------------------------------------------------- the engine

/** An engine through a relay (or straight), welcomed `rtt` ms after its hello by a hub that has `features`. */
async function engineOn(t: TestContext, rtt: number, opts: Partial<EngineOptions> = {}, features = [SLOW_LINK_TUNING]) {
  mock(t);
  const { made, Socket } = sockets();
  const told: Status[] = [];
  const engine = new Engine({
    url: "https://pill.link/pair/hub",
    token: "t",
    disk: new NoDisk(),
    locks: null,
    socket: Socket,
    relay: RELAY,
    waitFirst: 100,
    waitMost: 100,
    post: (m: ToPage) => {
      if (m.op === "status") told.push(m.status);
    },
    ...opts,
  });
  t.after(() => engine.stop());
  await engine.start();
  await settle();
  const greeted = async (ms: number, says = features) => {
    const ws = made.at(-1)!;
    ws.open();
    pass(t, ms);
    ws.hear(welcome(says));
    ws.hear({ t: "caught_up", rev: 1 });
    await settle();
    return ws;
  };
  await greeted(rtt);
  /** The next measuring ping, answered `ms` after it went. */
  const roundTrip = async (ms: number) => {
    const ws = made.at(-1)!;
    const pings = () => ws.sent.filter((f) => f.t === "ping");
    const before = pings().length;
    for (let i = 0; pings().length === before; i++) {
      assert.ok(i < 60, "a ping within a minute");
      pass(t, 1_000);
    }
    pass(t, ms);
    ws.hear({ t: "pong", n: pings().at(-1)!.n });
    await settle();
  };
  const paces = (ws = made.at(-1)!) => ws.sent.filter((f) => f.t === "pace").map((f) => f.low_bandwidth);
  const hello = (ws = made.at(-1)!) => ws.sent.find((f) => f.t === "hello")!;
  const redial = async (ms: number, says = features) => {
    const n = made.length;
    made.at(-1)!.readyState = 3;
    made.at(-1)!.onclose?.({ type: "close", code: 1006, reason: "gone" });
    for (let i = 0; made.length === n && i < 50; i++) pass(t, 50);
    return greeted(ms, says);
  };
  return { engine, made, told, roundTrip, paces, hello, redial, last: () => told.at(-1)! };
}

test("a line through a relay is on a slow link from the first slow round trip, and no more after two quick ones", async (t) => {
  const { engine, last, roundTrip, paces } = await engineOn(t, 1_000);
  assert.deepEqual([last().slowLink, last().rttMs, last().lowBandwidth], [true, 1_000, "auto"]);
  assert.deepEqual(paces(), [true]);
  // Between the two bounds it stays as it was, and one quick (smoothed) round trip does not end it.
  while (engine.line.srttMs! > 300) {
    await roundTrip(50);
    assert.equal(engine.slowLink, true, `smoothed ${engine.line.srttMs}`);
  }
  await roundTrip(50);
  assert.equal(engine.slowLink, false, "two in a row");
  assert.equal(last().slowLink, false);
  assert.deepEqual(paces(), [true, false]);
});

test("two slow round trips in a row say so before the smoothed one does; one alone does not", async (t) => {
  const { engine, roundTrip, paces } = await engineOn(t, 100);
  assert.equal(engine.slowLink, false);
  for (const ms of [460, 100, 460, 100]) {
    await roundTrip(ms);
    assert.equal(engine.slowLink, false, `after ${ms}`);
  }
  await roundTrip(460);
  await roundTrip(460);
  assert.ok(engine.line.srttMs! < 500);
  assert.equal(engine.slowLink, true);
  assert.deepEqual(paces(), [true]);
});

test("round trips that wander between the bounds never flap", async (t) => {
  const { engine, roundTrip, paces } = await engineOn(t, 600);
  for (let i = 0; i < 12; i++) await roundTrip(i % 2 ? 320 : 480);
  assert.equal(engine.slowLink, true);
  assert.deepEqual(paces(), [true]);
});

test("a hub that did not say `slow_link_tuning` is told nothing, on this line or the next", async (t) => {
  assert.ok(FEATURES.includes(SLOW_LINK_TUNING));
  const { engine, paces, hello, redial, last } = await engineOn(t, 1_000, {}, ["app_version"]);
  engine.setLowBandwidth("on");
  engine.setLowBandwidth("off");
  engine.setLowBandwidth("on");
  assert.equal(last().slowLink, true, "the page is told all the same");
  assert.deepEqual(paces(), []);
  await redial(1_000, ["app_version"]);
  assert.equal(hello().low_bandwidth, undefined);
  assert.deepEqual(paces(), []);
});

test("a hub that said it is told in the next hello, so its catch-up is paced; one gone back to an older version is told nothing after", async (t) => {
  const { made, paces, hello, redial } = await engineOn(t, 1_000);
  assert.equal(hello(made[0]).low_bandwidth, undefined, "not known yet: said after the welcome");
  await redial(1_000);
  assert.equal(hello().low_bandwidth, true);
  assert.deepEqual(paces(), [], "said already");
  await redial(1_000, []);
  assert.deepEqual(paces(), []);
  await redial(1_000, []);
  assert.equal(hello().low_bandwidth, undefined);
});

test("said slow in the hello, a link found quick at the welcome is taken back", async (t) => {
  const { engine, paces, hello, redial } = await engineOn(t, 1_000);
  engine.setLowBandwidth("on");
  await redial(50);
  assert.equal(hello().low_bandwidth, true);
  engine.setLowBandwidth("off");
  assert.deepEqual(paces(), [false]);
});

test("`on` and `off` stand whatever is measured, and `auto` goes back to it", async (t) => {
  for (const [mode, rtt, slow] of [["on", 50, true], ["off", 2_000, false]] as Array<[LowBandwidth, number, boolean]>) {
    await t.test(mode, async (t) => {
      const { engine, last, paces } = await engineOn(t, rtt, { lowBandwidth: mode });
      assert.deepEqual([last().slowLink, last().lowBandwidth, last().rttMs], [slow, mode, rtt]);
      assert.deepEqual(paces(), slow ? [true] : []);
      engine.handle({ op: "low_bandwidth", mode: "auto" });
      assert.deepEqual([last().slowLink, last().lowBandwidth], [!slow, "auto"]);
      assert.deepEqual(paces(), slow ? [true, false] : [true]);
      engine.handle({ op: "low_bandwidth", mode: "sideways" as LowBandwidth });
      assert.equal(last().lowBandwidth, "auto", "a word it does not know is none");
    });
  }
});

test("a line straight to the hub is never slow by itself, and is not pinged for it", async (t) => {
  const { engine, made, last } = await engineOn(t, 2_000, { relay: undefined, url: "wss://hub.example.com/" });
  assert.deepEqual([last().slowLink, last().rttMs], [false, 2_000]);
  assert.equal(engine.line.measureEvery, 0);
  pass(t, 20_000);
  assert.deepEqual(made[0]!.sent.filter((f) => f.t === "ping"), []);
  engine.setLowBandwidth("on");
  assert.equal(last().slowLink, true, "but as the person says");
});

test("a hidden page is not measured, and the round trip is none while no line is open", async (t) => {
  const { engine, made, last } = await engineOn(t, 1_000);
  assert.ok(engine.line.measureEvery > 0);
  engine.handle({ op: "shown", visible: false });
  assert.equal(engine.line.measureEvery, 0);
  engine.handle({ op: "shown", visible: true });
  assert.ok(engine.line.measureEvery > 0);
  made[0]!.readyState = 3;
  made[0]!.onclose?.({ type: "close", code: 1006, reason: "gone" });
  assert.deepEqual([last().line, last().rttMs, last().slowLink], ["offline", null, true], "the link is as it was until measured again");
});

test("ways that come to a line open already on a slow relay go by what was measured of it", async (t) => {
  for (const [rtt, slow] of [[1_000, true], [50, false]] as const) {
    await t.test(`${rtt} ms`, async (t) => {
      const { engine, roundTrip } = await engineOn(t, rtt);
      engine.handle({ op: "routes", routes: [directRoute("tailscale", TAIL)] });
      const multi = (engine as unknown as { multi: { slow: boolean; last: LastRoute | null } }).multi;
      const kept = () => (engine as unknown as { lastRoute: LastRoute | null }).lastRoute;
      assert.equal(multi.slow, slow, "better ways are tried less often from the start");
      assert.deepEqual([multi.last?.kind, multi.last?.rttMs], ["relay", slow ? rtt : undefined]);
      assert.equal(kept()?.rttMs, slow ? rtt : undefined, "kept for the next start");
      if (slow) return;
      // Found slow only later: kept then.
      while (!engine.slowLink) await roundTrip(2_000);
      assert.equal(multi.slow, true);
      assert.ok(kept()!.rttMs! > 300);
    });
  }
});

// -------------------------------------------------------- live screens

const BOTH = [SLOW_LINK_TUNING, CUA_FRAME_DEFERRAL];
const ONE = "thr_01JD0000000000000000000001";
const TWO = "thr_01JD0000000000000000000002";
const SESSION = "ise_01JD0000000000000000000001";

/** An engine on a slow relay whose hub has `features`, ONE and TWO on screen; `pages`, what it told the page. */
async function screensOn(t: TestContext, features = BOTH) {
  const pages: ToPage[] = [];
  const told: Status[] = [];
  const on = await engineOn(t, 1_000, { post: (m) => void (pages.push(m), m.op === "status" && told.push(m.status)) }, features);
  let id = 1;
  const show = (thread: string) => {
    const sub = id++;
    on.engine.handle({ op: "sub", sub, what: { thread } });
    return () => on.engine.handle({ op: "unsub", sub });
  };
  const hides = { [ONE]: show(ONE), [TWO]: show(TWO) };
  /** Every `pace` of a line, without its `t`. */
  const said = (ws = on.made.at(-1)!) => ws.sent.filter((f) => f.t === "pace").map(({ t: _t, ...rest }) => rest);
  const screens = (thread: string) => pages.filter((m) => m.op === "live_screen" && m.thread === thread).at(-1) as Extract<ToPage, { op: "live_screen" }> | undefined;
  return { ...on, pages, last: () => told.at(-1)!, show, hides, said, screens, hear: (frame: object) => (on.made.at(-1)!.hear(frame), settle()) };
}

const held = (thread_id: string, seq: number, more: object = {}) => ({ t: "live_screen_held", thread_id, seq, timestamp_ms: 1, active_app: "Safari", ...more });
const picture = (thread_id: string, seq: number) => ({ t: "cua_pip", thread_id, seq, timestamp_ms: 1, mime_type: "image/png", width: 1, height: 1, data_base64: "AA==" });

test("nothing is said of live screens until the page asks, and then only on a slow link", async (t) => {
  assert.ok(FEATURES.includes(CUA_FRAME_DEFERRAL));
  const { engine, said, last } = await screensOn(t);
  assert.deepEqual(said(), [{ low_bandwidth: true }], "slow alone asks for nothing");
  assert.equal(last().liveScreensDeferred, undefined);
  engine.handle({ op: "defer_live_screens", defer: true });
  engine.setDeferLiveScreens(true);
  assert.deepEqual(said().slice(1), [{ low_bandwidth: true, defer_live_screens: true }], "once");
  assert.equal(last().liveScreensDeferred, true);
  engine.setLowBandwidth("off");
  assert.deepEqual(said().at(-1), { low_bandwidth: false });
  assert.equal(last().liveScreensDeferred, undefined);
  engine.setLowBandwidth("on");
  assert.deepEqual(said().at(-1), { low_bandwidth: true, defer_live_screens: true });
  engine.setDeferLiveScreens(false);
  assert.deepEqual(said().at(-1), { low_bandwidth: true });
});

test("a hub that did not say `cua_frame_deferral` is never sent its fields, on this line or the next", async (t) => {
  for (const features of [[SLOW_LINK_TUNING], [CUA_FRAME_DEFERRAL], []]) {
    await t.test(features.join() || "neither", async (t) => {
      const { engine, made, redial, last } = await screensOn(t, features);
      engine.setDeferLiveScreens(true);
      engine.allowLiveScreen(ONE, true);
      assert.equal(last().liveScreensDeferred, undefined);
      await redial(1_000, features);
      for (const ws of made) for (const f of ws.sent) assert.ok(!("defer_live_screens" in f) && !("live_screen_threads" in f), JSON.stringify(f));
    });
  }
});

test("a thread's live screen is asked for while it is on screen, and no longer", async (t) => {
  const { engine, made, said, screens, hides, show } = await screensOn(t);
  engine.setDeferLiveScreens(true);
  engine.handle({ op: "live_screen", thread: ONE, allow: true });
  engine.allowLiveScreen(ONE, true);
  assert.deepEqual(said().at(-1), { low_bandwidth: true, defer_live_screens: true, live_screen_threads: [ONE] });
  assert.equal(screens(ONE)?.allowed, true);
  engine.allowLiveScreen(TWO, true);
  assert.deepEqual(said().at(-1)!.live_screen_threads, [ONE, TWO]);
  engine.allowLiveScreen(TWO, false);
  assert.deepEqual(said().at(-1)!.live_screen_threads, [ONE]);
  const before = said().length;
  engine.allowLiveScreen("thr_01JD0000000000000000000009", true);
  engine.allowLiveScreen("thr_bad", true);
  assert.equal(said().length, before, "only of a thread on screen");
  // Its last view gone, the asking goes with it: opened again, it is held back again.
  const again = show(ONE);
  hides[ONE]!();
  assert.equal(screens(ONE)?.allowed, true, "another view of it is left");
  again();
  assert.deepEqual(made.at(-1)!.sent.slice(-2).map((f) => f.t), ["close", "pace"]);
  assert.equal(said().at(-1)!.live_screen_threads, undefined);
  assert.equal(screens(ONE)?.allowed, false);
  show(ONE);
  assert.equal(said().at(-1)!.live_screen_threads, undefined);
});

test("no more threads are asked for than a hub reads: the first asked for makes way", async (t) => {
  const { engine, said, show, screens } = await screensOn(t);
  engine.setDeferLiveScreens(true);
  const threads = Array.from({ length: LIVE_SCREEN_THREADS_MOST + 1 }, (_, n) => `thr_01JD00000000000000000001${String(n).padStart(2, "0")}`);
  for (const thread of threads) {
    show(thread);
    engine.allowLiveScreen(thread, true);
  }
  assert.deepEqual(said().at(-1)!.live_screen_threads, threads.slice(1));
  assert.equal(screens(threads[0]!)?.allowed, false, "and the page is told");
});

test("a new line is told right after its hello, ahead of the threads it opens; one gone back to an older hub is not told after", async (t) => {
  const { engine, made, redial, said, last } = await screensOn(t);
  engine.setDeferLiveScreens(true);
  engine.allowLiveScreen(TWO, true);
  await redial(1_000, BOTH);
  const sent = made.at(-1)!.sent;
  assert.deepEqual(sent.slice(0, 2).map((f) => f.t), ["hello", "pace"]);
  assert.equal(sent[0]!.low_bandwidth, true);
  assert.deepEqual(said(), [{ low_bandwidth: true, defer_live_screens: true, live_screen_threads: [TWO] }], "once, whole");
  assert.ok(sent.findIndex((f) => f.t === "open") > 1);
  // Updated back to a hub that cannot: it held nothing, and is told so plainly.
  await redial(1_000, [SLOW_LINK_TUNING]);
  assert.deepEqual(said().at(-1), { low_bandwidth: true });
  assert.equal(last().liveScreensDeferred, undefined);
  await redial(1_000, [SLOW_LINK_TUNING]);
  assert.deepEqual(said(), []);
});

test("a new line is told which pictures came, of the threads asked for: one that never did is sent again", async (t) => {
  const { engine, made, redial, hear, said, hides, show } = await screensOn(t);
  const browser = (seq: number) => ({ t: "integration_pip", session_id: SESSION, thread_id: ONE, kind: "browser_use_cloud", seq, timestamp_ms: 7, mime_type: "image/png", width: 1, height: 1, data_base64: "AA==" });
  const back = async () => {
    await redial(1_000, BOTH);
    assert.equal(said().length, 1, "said once, ahead of the threads it opens");
    assert.deepEqual(made.at(-1)!.sent.slice(0, 2).map((f) => f.t), ["hello", "pace"]);
    return said()[0]!.live_screens_received;
  };
  engine.setDeferLiveScreens(true);
  await hear(held(ONE, 1));
  engine.allowLiveScreen(ONE, true);
  assert.equal(await back(), undefined, "asked for, and lost on its way");

  const before = said().length;
  await hear(picture(ONE, 1));
  await hear(picture(ONE, 2));
  await hear(browser(9));
  await hear(picture(TWO, 5));
  await hear(picture("thr_01JD0000000000000000000009", 1));
  assert.equal(said().length, before, "a picture that comes is no reason to say anything");
  const [desktop, session] = [{ thread_id: ONE, seq: 2, timestamp_ms: 1 }, { thread_id: ONE, session_id: SESSION, seq: 9, timestamp_ms: 7 }];
  assert.deepEqual(await back(), [desktop, session], "the newest of each screen, of the thread asked for alone");
  assert.deepEqual(await back(), [desktop, session], "still so on the line after");

  // A screen that is no more, one asked for anew, and a thread closed.
  await hear({ t: "live_screen_held", thread_id: ONE, session_id: SESSION, seq: 0, timestamp_ms: 0, ended: true });
  assert.deepEqual(await back(), [desktop]);
  engine.allowLiveScreen(ONE, false);
  engine.allowLiveScreen(ONE, true);
  assert.equal(said().at(-1)!.live_screens_received, undefined);
  assert.equal(await back(), undefined, "the page asked for it again: it may draw it no more");
  await hear(picture(ONE, 3));
  hides[ONE]!();
  show(ONE);
  engine.allowLiveScreen(ONE, true);
  assert.equal(await back(), undefined);

  // No more than a hub reads: the latest.
  for (let n = 0; n <= LIVE_SCREENS_RECEIVED_MOST; n++) await hear({ ...browser(n + 1), session_id: `ise_01JD00000000000000000001${String(n).padStart(2, "0")}` });
  const all = (await back()) as { seq: number }[];
  assert.deepEqual([all.length, all[0]!.seq, all.at(-1)!.seq], [LIVE_SCREENS_RECEIVED_MOST, 2, LIVE_SCREENS_RECEIVED_MOST + 1]);
  // Nothing is held back: nothing is said of them.
  engine.setDeferLiveScreens(false);
  assert.deepEqual(said().at(-1), { low_bandwidth: true });
});

test("what a held screen shows stands until its picture comes, each screen's its own", async (t) => {
  const { engine, hear, screens, pages, hides } = await screensOn(t);
  engine.setDeferLiveScreens(true);
  await hear(held(ONE, 1));
  await hear(held(ONE, 4, { active_app: "Mail", last_action_label: "Typed" }));
  await hear({ t: "live_screen_held", thread_id: ONE, session_id: SESSION, seq: 9, timestamp_ms: 1, url: "https://example.com/" });
  await hear(held("thr_01JD0000000000000000000009", 1));
  assert.deepEqual(screens(ONE)?.held.map((h) => [h.session_id, h.seq, h.active_app, h.url]), [[undefined, 4, "Mail", undefined], [SESSION, 9, undefined, "https://example.com/"]]);
  assert.equal(screens("thr_01JD0000000000000000000009"), undefined, "not on screen here");
  assert.ok(!pages.some((m) => m.op === "cua_pip" || m.op === "integration_pip"), "never as a picture with none in it");
  await hear(picture(ONE, 4));
  assert.deepEqual(screens(ONE)?.held.map((h) => h.session_id), [SESSION], "the same number is its picture");
  hides[ONE]!();
  assert.deepEqual(screens(ONE)?.held, []);
});

test("a thread nobody sees any more, its screen held back or asked for, is closed on the hub at once: the same words are never said twice", async (t) => {
  const { engine, made, hear, screens, said, hides, show } = await screensOn(t);
  const [one, two] = [1, 2]; // the views of ONE and TWO
  const since = (from: number) => made.at(-1)!.sent.slice(from).map((f) => [f.t, f.thread].filter(Boolean).join(" "));
  const now = () => made.at(-1)!.sent.length;
  engine.setDeferLiveScreens(true);

  // Held back, then at rest: closed with no frame to tell, and what was held of it goes. Late words stand for nothing.
  await hear(held(ONE, 1));
  let at = now();
  engine.handle({ op: "rest", sub: one });
  assert.deepEqual(since(at), [`close ${ONE}`]);
  assert.deepEqual(screens(ONE)?.held, []);
  await hear(held(ONE, 2));
  assert.deepEqual([since(at), screens(ONE)?.held], [[`close ${ONE}`], []]);
  // Shown again it is opened, so the hub says the words anew.
  engine.handle({ op: "wake", sub: one });
  assert.deepEqual(since(at), [`close ${ONE}`, `open ${ONE}`]);
  await hear(held(ONE, 2));
  assert.deepEqual(screens(ONE)?.held.map((h) => h.seq), [2]);

  // One with no screen rests with the hub untold, until the first words of one.
  at = now();
  engine.handle({ op: "rest", sub: two });
  assert.deepEqual(since(at), []);
  await hear(held(TWO, 1));
  assert.deepEqual([since(at), screens(TWO)], [[`close ${TWO}`], undefined]);
  // So does one let go of; a screen that ended is no reason to close it.
  engine.handle({ op: "wake", sub: two });
  hides[TWO]!();
  await hear({ t: "live_screen_held", thread_id: TWO, seq: 0, timestamp_ms: 0, ended: true });
  assert.deepEqual(since(at), [`close ${TWO}`, `open ${TWO}`]);
  await hear(held(TWO, 1));
  assert.deepEqual(since(at), [`close ${TWO}`, `open ${TWO}`, `close ${TWO}`]);

  // Asked for: the asking ends as nobody sees it, on both sides. A view at rest beside the one that goes sees nothing.
  engine.allowLiveScreen(ONE, true);
  show(ONE);
  engine.handle({ op: "rest", sub: 3 });
  at = now();
  hides[ONE]!();
  assert.deepEqual(since(at), [`close ${ONE}`, "pace"]);
  assert.equal(said().at(-1)!.live_screen_threads, undefined);
  engine.handle({ op: "wake", sub: 3 });
  assert.deepEqual([screens(ONE)?.allowed, since(at).at(-1)], [false, `open ${ONE}`]);
});

test("nothing stands as held back that a hub may not send: no line, a new one, or one whose pictures all come", async (t) => {
  const { engine, made, redial, hear, screens, last } = await screensOn(t);
  engine.setDeferLiveScreens(true);
  const seqs = (thread = ONE) => screens(thread)?.held.map((h) => h.seq);
  const hold = async (seq: number) => {
    await hear(held(ONE, seq));
    await hear(held(TWO, seq));
    assert.deepEqual([seqs(ONE), seqs(TWO)], [[seq], [seq]]);
  };

  // Asked for, it stands until its picture comes.
  await hold(1);
  engine.allowLiveScreen(ONE, true);
  assert.deepEqual([screens(ONE)?.allowed, seqs(ONE)], [true, [1]]);
  engine.allowLiveScreen(ONE, false);

  // The line drops: gone at once, and told anew on the next.
  const dropped = made.at(-1)!;
  dropped.readyState = 3;
  dropped.onclose?.({ type: "close", code: 1006, reason: "gone" });
  dropped.onclose = null;
  await settle();
  assert.deepEqual([seqs(ONE), seqs(TWO)], [[], []]);
  await redial(1_000, BOTH);
  await hold(2);

  // A new line, the asking kept: the hub is asked for it again, and sends it.
  engine.allowLiveScreen(ONE, true);
  await redial(1_000, BOTH);
  assert.deepEqual([screens(ONE)?.allowed, seqs(ONE), seqs(TWO)], [true, [], []]);
  assert.deepEqual(made.at(-1)!.sent.find((f) => f.t === "pace")!.live_screen_threads, [ONE]);
  await hear(picture(ONE, 2));
  engine.allowLiveScreen(ONE, false);

  // Its pictures all come: turned off, or the link quick; words still on their way say nothing.
  for (const [off, on] of [
    [() => engine.setDeferLiveScreens(false), () => engine.setDeferLiveScreens(true)],
    [() => engine.setLowBandwidth("off"), () => engine.setLowBandwidth("on")],
  ] as const) {
    await hold(3);
    off();
    assert.equal(last().liveScreensDeferred, undefined);
    assert.deepEqual([seqs(ONE), seqs(TWO)], [[], []]);
    await hear(held(ONE, 4));
    assert.deepEqual(seqs(ONE), []);
    on();
  }

  // A hub gone back to one that cannot.
  await hold(5);
  await redial(1_000, [SLOW_LINK_TUNING]);
  assert.deepEqual([seqs(ONE), seqs(TWO)], [[], []]);
});

test("a screen that is no more is not held back, and says no words", async (t) => {
  const { engine, hear, screens } = await screensOn(t);
  engine.setDeferLiveScreens(true);
  await hear(held(ONE, 1));
  await hear(held(ONE, 2, { session_id: SESSION }));
  await hear({ t: "live_screen_held", thread_id: ONE, session_id: SESSION, seq: 0, timestamp_ms: 0, ended: true });
  assert.deepEqual(screens(ONE)?.held.map((h) => [h.session_id, h.seq]), [[undefined, 1]]);
  await hear({ t: "live_screen_held", thread_id: ONE, seq: 0, timestamp_ms: 0, ended: true });
  assert.deepEqual(screens(ONE)?.held, []);
});

test("the page reads how a thread's live screens stand, and asks", () => {
  const posted: unknown[] = [];
  let hear: (event: MessageEvent) => void = () => {};
  const port: Port = { postMessage: (m) => void posted.push(m), addEventListener: (_type, listener) => void (hear = listener) };
  const pill = new Pill(port);
  const say = (m: object) => hear({ data: m } as MessageEvent);
  const moved: string[] = [];
  const off = pill.onLiveScreen((thread) => moved.push(thread));
  assert.deepEqual(pill.liveScreen(ONE), { deferred: false, allowed: false, held: [] });
  say({ op: "status", status: { ...pill.status, liveScreensDeferred: true } });
  assert.deepEqual(pill.liveScreen(ONE), { deferred: true, allowed: false, held: [] });
  const { t: _t, ...one } = held(ONE, 1);
  say({ op: "live_screen", thread: ONE, allowed: false, held: [one] });
  assert.deepEqual(pill.liveScreen(ONE), { deferred: true, allowed: false, held: [one] });
  pill.setDeferLiveScreens(true);
  pill.allowLiveScreen(ONE, true);
  say({ op: "live_screen", thread: ONE, allowed: true, held: [one] });
  assert.deepEqual(pill.liveScreen(ONE), { deferred: false, allowed: true, held: [one] }, "asked for, its picture on its way");
  say({ op: "live_screen", thread: ONE, allowed: false, held: [] });
  off();
  say({ op: "live_screen", thread: TWO, allowed: true, held: [] });
  assert.deepEqual(moved, [ONE, ONE, ONE]);
  assert.deepEqual(posted.filter((m) => /live_screen/.test((m as { op: string }).op)), [{ op: "defer_live_screens", defer: true }, { op: "live_screen", thread: ONE, allow: true }]);
});

test("a dial through a relay is given both its answers' time", () => {
  assert.equal(RELAY_DIAL_MOST, 65_000);
});
