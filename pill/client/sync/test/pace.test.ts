// The relay's byte budget on its own (`pace.ts`): what a message costs the relay, as the tunnel really seals it; what
// one message may carry; and the pacer's turns: large ones in the order offered, small ones in the reserve and past
// large ones that wait (never past one they depend on, nor for ever), one that can never fit refused, a new line starting from nothing; an answer freeing all sent before it, and read
// receipts freeing what the hub has read before it answers.

import { test } from "node:test";
import assert from "node:assert/strict";

import "fake-indexeddb/auto";

import {
  ENVELOPE,
  NARROW_FRAGMENT,
  OVERTAKE_MOST,
  Pacer,
  RECEIPT_FROM,
  RELAY_IN_FLIGHT,
  RELAY_IN_FLIGHT_512,
  RELAY_IN_FLIGHT_WIDE,
  RELAY_MESSAGE_MOST,
  RELAY_MESSAGE_MOST_512,
  RELAY_MESSAGE_MOST_WIDE,
  RELAY_SMALL,
  WIDEST_FRAGMENT,
  base64Cost,
  base64Most,
  relayCost,
  subjectsOf,
} from "../src/pace.js";
import type { Turn } from "../src/pace.js";
import { IdbDisk, keptOffDevice } from "../src/disk.js";
import { Sealer, sealMessage } from "../src/pill_link/tunnel.js";

const KiB = 1024;
const MiB = 1024 * KiB;
/** What the Cloudflare relay holds of one stream before it closes the line (4029), and the hub's credit. */
const DO_STREAM_MOST = 1 * MiB;
const WINDOW = 64 * KiB;

test("a message costs the relay exactly what the tunnel seals of it, plus 128 a frame", () => {
  const sealer = new Sealer(new Uint8Array(32).fill(3));
  for (const n of [1, 100, 16 * KiB - 1, 16 * KiB, 16 * KiB + 1, 700 * KiB + 3, 2 * MiB]) {
    const sealed = sealMessage(sealer, new Uint8Array(n)).reduce((sum, f) => sum + f.length + 128, 0);
    assert.equal(relayCost(n), sealed, `a message of ${n} bytes`);
  }
});

test("the budget leaves the relay room; one message alone stays under what the relay holds", () => {
  assert.ok(RELAY_IN_FLIGHT < RELAY_MESSAGE_MOST);
  assert.ok(DO_STREAM_MOST - RELAY_MESSAGE_MOST >= WINDOW, "a window's room past the largest message");
  assert.ok(DO_STREAM_MOST - RELAY_IN_FLIGHT >= 4 * WINDOW, "four windows past the budget");
  // A 512 KiB upload piece fits the budget once, not twice.
  assert.ok(base64Cost(512 * KiB) <= RELAY_IN_FLIGHT);
  assert.ok(2 * base64Cost(512 * KiB) > RELAY_IN_FLIGHT);
  // The most one message carries as base64: exactly at the edge.
  const most = base64Most();
  assert.ok(base64Cost(most) <= RELAY_MESSAGE_MOST);
  assert.ok(base64Cost(most + 1) > RELAY_MESSAGE_MOST);
  assert.ok(most > 700 * KiB && most < 740 * KiB, `${most}`);
  assert.equal(base64Most(base64Cost(1000)), 1000 + 2, "base64 comes in threes");
  assert.equal(base64Cost(0), relayCost(ENVELOPE));
});

test("a message sealed in 512 KiB fragments costs the relay exactly what the tunnel seals of it; 16 KiB unless said", () => {
  const wide = new Sealer(new Uint8Array(32).fill(4), null, WIDEST_FRAGMENT);
  for (const n of [1, 512 * KiB - 1, 512 * KiB, 512 * KiB + 1, 2 * MiB + 9]) {
    const sealed = sealMessage(wide, new Uint8Array(n)).reduce((sum, f) => sum + f.length + 128, 0);
    assert.equal(relayCost(n, WIDEST_FRAGMENT), sealed, `a message of ${n} bytes`);
  }
  // Left out (or less than version 1's), the cost is version 1's: the most frames, never too little.
  assert.equal(relayCost(MiB), relayCost(MiB, NARROW_FRAGMENT));
  assert.equal(relayCost(MiB, 0), relayCost(MiB));
  assert.ok(relayCost(MiB, WIDEST_FRAGMENT) < relayCost(MiB));
});

test("a relay's tier sets the bounds: 16 KiB and 256 KiB as ever, 512 KiB holds 8 MiB a stream", () => {
  assert.equal(RELAY_IN_FLIGHT, 768 * KiB);
  assert.equal(RELAY_MESSAGE_MOST, 960 * KiB);
  assert.equal(RELAY_IN_FLIGHT_WIDE, 3 * MiB);
  assert.equal(RELAY_MESSAGE_MOST_WIDE, 4 * MiB - 256 * KiB);
  assert.equal(RELAY_IN_FLIGHT_512, 6 * MiB);
  assert.equal(RELAY_MESSAGE_MOST_512, 8 * MiB - 256 * KiB);
  // The same room left as the narrower tiers leave: a quarter of the stream past the budget, a margin past one message.
  assert.ok(8 * MiB - RELAY_MESSAGE_MOST_512 >= 4 * WINDOW);
  assert.ok(8 * MiB - RELAY_IN_FLIGHT_512 >= 8 * MiB / 4);

  const p = new Pacer<string>(() => true);
  const bounds = () => [p.most, p.messageMost, p.fragment];
  p.reset(true, WIDEST_FRAGMENT);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT_512, RELAY_MESSAGE_MOST_512, WIDEST_FRAGMENT], "512 KiB");
  p.reset(true, 256 * KiB);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT_WIDE, RELAY_MESSAGE_MOST_WIDE, NARROW_FRAGMENT], "256 KiB: as before, costs at 16 KiB");
  p.reset(true, 64 * KiB);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT_WIDE, RELAY_MESSAGE_MOST_WIDE, NARROW_FRAGMENT], "past 16 KiB, under 512 KiB: wide");
  p.reset(true, true);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT_WIDE, RELAY_MESSAGE_MOST_WIDE, NARROW_FRAGMENT], "wide said as a flag");
  p.reset(true, NARROW_FRAGMENT);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT, RELAY_MESSAGE_MOST, NARROW_FRAGMENT], "16 KiB");
  p.reset(true);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT, RELAY_MESSAGE_MOST, NARROW_FRAGMENT], "not known: narrow");
  p.reset(true, WIDEST_FRAGMENT);
  p.reset(false);
  assert.deepEqual(bounds(), [RELAY_IN_FLIGHT, RELAY_MESSAGE_MOST, NARROW_FRAGMENT], "a direct line after a 512 KiB one");

  // On the 512 KiB tier: eleven binary upload pieces (510 KiB and their command, one fragment each) fit, a twelfth waits.
  p.reset(true, WIDEST_FRAGMENT);
  const piece = relayCost(512 * KiB - 64, WIDEST_FRAGMENT);
  for (let i = 0; i < 11; i++) assert.equal(p.offer(`u${i}`, piece, `u${i}`), "go", `piece ${i}`);
  assert.equal(p.offer("u11", piece, "u11"), "wait");
  assert.equal(p.tooLarge(RELAY_MESSAGE_MOST_512), false);
  assert.equal(p.tooLarge(RELAY_MESSAGE_MOST_512 + 1), true);
  // The same pieces on a 256 KiB line: five go, as before.
  p.reset(true, 256 * KiB);
  const old = relayCost(512 * KiB - 64);
  for (let i = 0; i < 5; i++) assert.equal(p.offer(`v${i}`, old, `v${i}`), "go", `piece ${i}`);
  assert.equal(p.offer("v5", old, "v5"), "wait");
});

/** A pacer whose sends are noted; `fail` makes the next ones fail. */
function pacer(most = 100, messageMost = 150, small = 10) {
  const sent: string[] = [];
  let fail = false;
  const p = new Pacer<string>((turn: Turn<string>) => (fail ? false : (sent.push(turn.item), true)), most, messageMost, small);
  return { p, sent, failNext: (on: boolean) => (fail = on) };
}

test("off, everything goes at once and nothing is held", () => {
  const { p } = pacer();
  assert.equal(p.offer("a", 1_000, "a"), "go");
  assert.equal(p.offer("b", 1_000, "b"), "go");
  assert.equal(p.inFlight, 0);
  assert.equal(p.tooLarge(1_000), false);
});

test("on: large ones in the order offered; a small one passes one that waits; one larger than the budget waits for room", () => {
  const { p, sent } = pacer();
  p.reset(true);
  assert.equal(p.offer("a", 60, "a"), "go");
  assert.equal(p.offer("b", 60, "b"), "wait");
  assert.equal(p.offer("c", 5, "c"), "go", "past b, as it fits");
  assert.equal(p.offer("d", 11, "d"), "wait", "not small: behind b, though it fits");
  assert.equal(p.inFlight, 65);
  assert.equal(p.waiting, 2);
  p.answered("a");
  assert.deepEqual(sent, ["b", "d"]);
  assert.equal(p.inFlight, 5 + 60 + 11, "a alone let go: c went after it");
  p.answered("a");
  assert.equal(p.inFlight, 76, "answered once, however often said");
  p.answered("nobody");
  assert.equal(p.inFlight, 76);
  assert.equal(p.offer("big", 140, "big"), "wait", "larger than the budget, and 216 would pass 150");
  p.answered("c");
  assert.equal(p.inFlight, 71, "c was read before b, though offered after it");
  p.answered("b");
  assert.deepEqual(sent, ["b", "d"], "151 would pass 150");
  p.answered("d");
  assert.deepEqual(sent, ["b", "d", "big"]);
  assert.equal(p.inFlight, 140);
  p.answered("big");
  assert.equal(p.inFlight, 0);
});

test("on: one larger than the budget goes beside a little held, within the most one message may", () => {
  const { p } = pacer(100, 150, 10);
  p.reset(true);
  assert.equal(p.offer("s", 10, "s"), "go");
  assert.equal(p.offer("big", 140, "big"), "go", "150 in all");
  assert.equal(p.offer("t", 1, "t"), "wait", "nothing past 150");
  p.answered("s");
  assert.equal(p.inFlight, 141);
  // One within the budget keeps to it.
  const other = pacer(100, 150, 10).p;
  other.reset(true);
  assert.equal(other.offer("s", 10, "s"), "go");
  assert.equal(other.offer("mid", 95, "mid"), "wait");
});

test("messages, opens and reads go at once past 256 KiB and 512 KiB pieces that wait, each freed as it is read", () => {
  const sent: string[] = [];
  const p = new Pacer<string>((turn) => (sent.push(turn.key), true));
  p.reset(true);
  const half = base64Cost(512 * KiB);
  const quarter = base64Cost(256 * KiB);
  const small = relayCost(400);
  assert.equal(p.offer("u0", half, ""), "go");
  assert.equal(p.offer("u1", half, ""), "wait");
  assert.equal(p.offer("u2", quarter, ""), "wait");
  const receipt = p.receipt()!;
  assert.ok(receipt > RECEIPT_FROM);
  for (let i = 0; i < 20; i++) assert.equal(p.offer(`s${i}`, small, ""), "go", `small ${i}`);
  assert.equal(p.waiting, 2);
  assert.equal(p.inFlight, half + 20 * small);
  assert.ok(p.inFlight <= RELAY_MESSAGE_MOST);
  // The receipt went before the small ones: it says only the first piece was read.
  p.receipted(receipt);
  assert.deepEqual(sent, ["u1"]);
  assert.equal(p.inFlight, 20 * small + half, "the small ones are still held");
  // A small one's answer frees the small ones before it, and not the piece it was offered after but sent before.
  p.answered("s9");
  assert.equal(p.inFlight, 10 * small + half);
  // One due again, now after all of it.
  const next = p.receipt()!;
  assert.ok(next > receipt);
  p.receipted(next);
  assert.deepEqual(sent, ["u1", "u2"]);
  assert.equal(p.inFlight, quarter);
  p.answered("u2");
  assert.equal(p.inFlight, 0);
  assert.equal(p.waiting, 0);
  assert.equal(p.receipt(), null, "nothing waits");
});

test("small ones never starve a large one: past a number or a sum of them, they wait until it has gone", () => {
  for (const cost of [1, 10]) {
    const { p, sent } = pacer(1_000, 1_100, 10);
    p.reset(true);
    assert.equal(p.offer("a", 995, "a"), "go");
    assert.equal(p.offer("big", 1_000, "big"), "wait");
    // Each small one is answered as the next is offered: something is always held.
    let passed = 0;
    let last = "a";
    while (p.offer(`s${passed}`, cost, `s${passed}`) === "go") {
      p.answered(last);
      last = `s${passed++}`;
      assert.ok(passed <= OVERTAKE_MOST, "bounded");
      assert.ok(p.inFlight > 0);
    }
    assert.equal(passed, Math.min(OVERTAKE_MOST, 100 / cost), `of ${cost}`);
    assert.deepEqual(sent, []);
    assert.equal(p.waiting, 2);
    p.answered(last);
    assert.deepEqual(sent, ["big", `s${passed}`], "the large one, then the small one that waited for it");
    // The next large one may be passed as often again.
    assert.equal(p.offer("big2", 1_000, "big2"), "wait");
    assert.equal(p.offer("t", cost, "t"), "go");
  }
});

test("a large one never passes a small one offered before it, and what waited is given back as offered", () => {
  const { p, sent } = pacer(100, 150, 10);
  p.reset(true);
  assert.equal(p.offer("a", 145, "a"), "go");
  assert.equal(p.offer("s", 10, "s"), "wait", "155 would pass 150");
  assert.equal(p.offer("b", 80, "b"), "wait");
  assert.equal(p.offer("t", 2, "t"), "wait", "147 fits, but s is first");
  assert.equal(p.offer("c", 60, "c"), "wait");
  p.answered("a");
  assert.deepEqual(sent, ["s", "t", "b"], "small ones in order, then the large ones");
  assert.equal(p.offer("u", 10, "u"), "go");
  assert.equal(p.offer("d", 60, "d"), "wait");
  assert.deepEqual(p.reset(true).map((t) => t.key), ["c", "d"]);
  assert.equal(p.offer("x", 145, "x"), "go");
  for (const [key, cost] of [["s1", 10], ["b1", 60], ["s2", 10], ["b2", 60]] as const) assert.equal(p.offer(key, cost, key), "wait");
  assert.deepEqual(p.reset(false).map((t) => t.key), ["s1", "b1", "s2", "b2"], "both lanes, as offered");
});

/** A frame as the engine paces it. */
const cmdOf = (name: string, args: Record<string, unknown>) => ({ frame: { t: "cmd", id: `c-${name}`, name, args } });
const getOf = (what: string, rest: Record<string, unknown> = {}) => ({ frame: { t: "get", req: 1, what, ...rest } });

test("a small command never passes a large one it depends on: the same upload, thread, page or command", () => {
  const run = (large: unknown, small: unknown) => {
    const p = new Pacer<unknown>(() => true, 100, 150, 10);
    p.reset(true);
    p.offer("held", 60, cmdOf("x.y", {}));
    assert.equal(p.offer("large", 60, large), "wait");
    return p.offer("small", 5, small);
  };
  const text = "long ".repeat(100);
  const upload = cmdOf("attachment.upload", { upload_id: "ul_1", offset: 0, done: false, data: new Uint8Array(300) });
  // Tied: its place is behind.
  assert.equal(run(upload, cmdOf("attachment.upload", { upload_id: "ul_1", offset: 300, done: true, data: "AA==" })), "wait", "the last piece");
  assert.equal(run(cmdOf("thread.send", { thread: "thr_1", text }), cmdOf("thread.send", { thread: "thr_1", text: "and" })), "wait", "the next message");
  assert.equal(run(cmdOf("thread.send", { thread: "thr_1", text }), cmdOf("thread.stop", { thread: "thr_1" })), "wait", "Stop, of what comes before it");
  assert.equal(run(cmdOf("wiki.write", { page: { slug: "a" }, body: text }), cmdOf("wiki.pin", { slug: "a" })), "wait", "at any depth");
  assert.equal(run(cmdOf("member.set_ui_prefs", { themes: [text] }), cmdOf("member.set_ui_prefs", { dark: true })), "wait", "the same setting");
  const row = "itm_01";
  assert.equal(run({ frame: { t: "cmd", id: "c", name: "a.b", args: { text }, expect: [{ row: { kind: "item", id: row }, rev: 3 }] } }, cmdOf("item.close", { item: row })), "wait", "a row the large one expects as it was");
  assert.equal(run(cmdOf("item.note", { item: row, text }), { frame: { t: "cmd", id: "c", name: "a.b", args: {}, expect: [{ row: { kind: "item", id: row }, rev: 3 }] } }), "wait", "and one the small one does");
  const deep = `/work/${"folder/".repeat(30)}`;
  for (const [a, b] of [["path", "path"], ["from", "target"], ["slug", "to"], ["paths", "path"]] as const) {
    assert.equal(run(cmdOf("a.b", { [a]: a === "paths" ? [`${deep}one`] : `${deep}one`, text }), cmdOf("c.d", { [b]: `${deep}one` })), "wait", `a long ${a}, by the same ${b}`);
  }
  assert.equal(run(getOf("dictation_chunk", { id: "d1", pcm_b64: text }), getOf("dictation_end", { id: "d1" })), "wait", "a recording's end");
  // Not tied: past it.
  assert.equal(run(upload, cmdOf("thread.send", { thread: "thr_1", text: "hi" })), "go");
  assert.equal(run(cmdOf("thread.send", { thread: "thr_1", text }), cmdOf("thread.rename", { thread: "thr_2", title: "x" })), "go");
  assert.equal(run(cmdOf("thread.send", { thread: "thr_1", text }), getOf("read", { name: "thread.get", args: { thread: "thr_1" } })), "go", "the hub reads beside commands");
  assert.equal(run(getOf("dictation_transcribe", { thread: "thr_1", audio_b64: text }), cmdOf("thread.send", { thread: "thr_1", text: "hi" })), "go");
  assert.equal(run(cmdOf("a.b", { path: `${deep}one`, text }), cmdOf("c.d", { path: `${deep}two` })), "go", "another long path");
  assert.equal(run(cmdOf("a.b", { text: `${deep}one` }), cmdOf("c.d", { text: `${deep}one` })), "go", "long text that names nothing");
  for (const s of subjectsOf(cmdOf("a.b", { path: "p".repeat(100_000) }))) assert.ok(s.length < 200, "a long name is held short");
  assert.equal(subjectsOf("no frame").size, 0);
  assert.equal(subjectsOf(null).size, 0);
});

test("all that is asked of one terminal goes in the order made: nothing small passes a long paste into it", () => {
  const at = (what: string, rest: Record<string, unknown> = {}) => getOf(what, { node: "nod_1", terminal_id: "pty-1", ...rest });
  const paste = at("terminal_input", { viewer_id: "v", seq: 1, data_b64: "A".repeat(300) });
  const behind = (small: unknown) => {
    const sent: string[] = [];
    const p = new Pacer<unknown>((turn) => (sent.push(turn.key), true), 100, 150, 10);
    p.reset(true);
    p.offer("held", 60, cmdOf("x.y", {}));
    assert.equal(p.offer("paste", 60, paste), "wait");
    const said = p.offer("small", 5, small);
    p.answered("held");
    return [said, ...sent];
  };
  const after = [
    at("terminal_input", { viewer_id: "v", seq: 2, data_b64: "DQ==" }),
    ...["terminal_resize", "terminal_unsubscribe", "terminal_close", "terminal_subscribe", "terminal_status"].map((what) => at(what)),
  ];
  for (const small of after) assert.deepEqual(behind(small), ["wait", "paste", "small"], small.frame.what);
  // Another terminal, on this machine or another, waits for none of it; nor does a message.
  for (const other of [{ terminal_id: "pty-2" }, { node: "nod_2" }]) assert.deepEqual(behind(at("terminal_input", { viewer_id: "v", seq: 1, data_b64: "DQ==", ...other })), ["go", "paste"]);
  assert.deepEqual(behind(cmdOf("thread.send", { thread: "thr_1", text: "hi" })), ["go", "paste"]);
});

test("a person's input on one desktop goes in the order made, a long text and what follows it alike", () => {
  const input = (event: Record<string, unknown>, more: Record<string, unknown> = {}) => getOf("cua_input", { thread: "thr_1", seq: 1, event, ...more });
  const one = subjectsOf(input({ kind: "type_text", text: "a".repeat(4000) }));
  assert.deepEqual([...one], [...subjectsOf(input({ kind: "press_key", key: "enter" }, { seq: 2, node: "nod_1" }))]);
  assert.equal([...subjectsOf(input({ kind: "press_key", key: "enter" }, { thread: "thr_2" }))].some((s) => one.has(s)), false, "another thread's waits for none of it");
});

test("a send that fails gives back what it counted: a large one is passed no more often for it", () => {
  let fail = false;
  const p = new Pacer<string>(() => !fail, 1_000, 1_100, 10);
  p.reset(true);
  assert.equal(p.offer("a", 1_000, "a"), "go");
  assert.equal(p.offer("big", 1_000, "big"), "wait");
  // Passed as often as it may be.
  for (let i = 0; i < 10; i++) assert.equal(p.offer(`s${i}`, 10, `s${i}`), "go");
  fail = true;
  p.answered("s9");
  assert.equal(p.waiting, 1, "the large one could not go");
  fail = false;
  assert.equal(p.offer("t", 10, "t"), "wait", "still its turn first");
  assert.equal(p.waiting, 2);
});

test("a small one tied to a large one waits in its lane, holds up no other small one, and is itself waited for", () => {
  const sent: string[] = [];
  const p = new Pacer<unknown>((turn) => (sent.push(turn.key), true), 100, 150, 10);
  p.reset(true);
  p.offer("held", 90, cmdOf("x.y", {}));
  const piece = (n: number) => cmdOf("attachment.upload", { upload_id: "ul_1", offset: n });
  assert.equal(p.offer("p1", 90, piece(1)), "wait");
  assert.equal(p.offer("p2", 5, piece(2)), "wait", "the last piece, small");
  assert.equal(p.offer("m", 5, cmdOf("thread.send", { thread: "thr_1", text: "hi" })), "go", "a message is not held up by it");
  assert.equal(p.offer("p3", 1, cmdOf("upload.forget", { upload: "ul_1" })), "wait", "tied to both pieces");
  p.answered("held");
  assert.deepEqual(sent, ["p1", "p2", "p3"]);
});

test("whatever is offered and however it is answered: never past the bounds, each lane in order, all of it goes, and what is held covers what the hub has not read", () => {
  let x = 12345;
  const rand = (n: number) => ((x = (Math.imul(x, 1103515245) + 12345) >>> 0) >>> 8) % n;
  for (let round = 0; round < 200; round++) {
    /** What went, in order, and how many of it the hub has read. */
    const line: Array<{ key: string; cost: number } | { ping: number }> = [];
    let readN = 0;
    const p = new Pacer<number>((turn) => (line.push({ key: turn.key, cost: turn.cost }), true), 100, 150, 10);
    p.reset(true);
    const offered: Array<{ key: string; cost: number }> = [];
    const check = () => {
      const unread = line.slice(readN).reduce((sum, m) => sum + ("cost" in m ? m.cost : 0), 0);
      assert.ok(unread <= p.inFlight, `round ${round}: ${unread} unread, ${p.inFlight} held`);
      assert.ok(p.inFlight <= 150, `round ${round}: ${p.inFlight} held`);
    };
    const receipt = () => {
      const n = p.receipt();
      if (n !== null) line.push({ ping: n });
    };
    const readOne = () => {
      const m = line[readN];
      if (!m) return;
      readN++;
      if ("ping" in m) p.receipted(m.ping);
      // Some are answered at once, some never: a receipt frees those.
      else if (rand(3) > 0) p.answered(m.key);
      receipt();
    };
    for (let i = 0; i < 60; i++) {
      if (rand(2)) {
        const m = { key: `${i}`, cost: rand(2) ? 1 + rand(10) : 11 + rand(140) };
        offered.push(m);
        if (p.offer(m.key, m.cost, i) === "go") line.push(m);
        else receipt();
      } else readOne();
      check();
    }
    for (let i = 0; p.waiting; i++) {
      assert.ok(i < 1_000, `round ${round}: ${p.waiting} never went`);
      assert.ok(readN < line.length, `round ${round}: ${p.waiting} wait on nothing`);
      readOne();
      check();
    }
    const went = line.flatMap((m) => ("key" in m ? [m.key] : []));
    assert.equal(went.length, offered.length);
    for (const small of [true, false]) {
      const lane = new Set(offered.filter((m) => m.cost <= 10 === small).map((m) => m.key));
      assert.deepEqual(went.filter((k) => lane.has(k)), [...lane], `round ${round}: ${small ? "small" : "large"} ones in order`);
    }
  }
});

test("on: small ones go into the reserve while a large one waits for its answer, up to the most one message may", () => {
  const { p } = pacer(100, 150, 10);
  p.reset(true);
  assert.equal(p.offer("big", 130, "big"), "go");
  assert.equal(p.offer("s1", 10, "s1"), "go", "small, within 150");
  assert.equal(p.offer("s2", 10, "s2"), "go");
  assert.equal(p.offer("s3", 10, "s3"), "wait", "160 would pass 150");
  assert.equal(p.offer("mid", 11, "mid"), "wait");
  assert.equal(p.waiting, 2);
  p.answered("s2");
  assert.equal(p.waiting, 0, "s2's answer says big and s1 were read too: s3 and mid go");
  assert.equal(p.inFlight, 10 + 11);
});

test("on: an answer frees what it answers and everything sent before it, never what went after", () => {
  const { p, sent } = pacer(100, 150, 10);
  p.reset(true);
  assert.equal(p.offer("a", 40, "a"), "go");
  assert.equal(p.offer("b", 40, "b"), "go");
  assert.equal(p.offer("c", 15, "c"), "go");
  assert.equal(p.offer("d", 40, "d"), "wait");
  p.answered("b");
  assert.equal(p.inFlight, 15 + 40, "a and b let go; c held; d went");
  assert.deepEqual(sent, ["d"]);
  p.answered("a");
  assert.equal(p.inFlight, 55, "a was let go already");
  p.answered("d");
  assert.equal(p.inFlight, 0, "d went after c: c was read before it");
});

test("on: a read receipt is due only while one waits behind bytes held, one at a time; its pong frees what went before it", () => {
  const { p, sent } = pacer(100, 150, 10);
  assert.equal(p.receipt(), null, "off: never");
  p.reset(true);
  assert.equal(p.offer("a", 60, "a"), "go");
  assert.equal(p.receipt(), null, "nothing waits");
  assert.equal(p.offer("b", 60, "b"), "wait");
  const n = p.receipt();
  assert.ok(n !== null && n > RECEIPT_FROM, `numbered apart from keepalives: ${n}`);
  assert.equal(p.receipt(), null, "one on its way already");
  p.receipted(1);
  p.receipted(n! + 1);
  assert.equal(p.inFlight, 60, "a keepalive's pong, or another number, frees nothing");
  p.receipted(n!);
  assert.deepEqual(sent, ["b"], "a was read: b goes before a is answered");
  assert.equal(p.inFlight, 60);
  p.receipted(n!);
  assert.equal(p.inFlight, 60, "once only");
  assert.equal(p.offer("c", 60, "c"), "wait");
  const m = p.receipt();
  assert.ok(m !== null && m > n!, "a new one, never reused");
  // b's answer comes before the receipt's pong: b is let go, c goes; the pong then frees only what went before it.
  p.answered("b");
  assert.deepEqual(sent, ["b", "c"]);
  p.receipted(m!);
  assert.equal(p.inFlight, 60, "c went after the receipt: still held");
  // A new line forgets the receipt on its way.
  assert.equal(p.offer("d", 60, "d"), "wait");
  const k = p.receipt();
  p.reset(true);
  p.receipted(k!);
  assert.equal(p.inFlight, 0);
  assert.equal(p.offer("e", 60, "e"), "go");
  assert.equal(p.offer("f", 60, "f"), "wait");
  assert.notEqual(p.receipt(), null, "due again on the new line");
});

test("on: a long run of failed sends neither recurses nor loses the frame that failed", () => {
  const { p, sent, failNext } = pacer(100, 150, 10);
  p.reset(true);
  assert.equal(p.offer("a", 90, "a"), "go");
  for (let i = 0; i < 10_000; i++) assert.equal(p.offer(`w${i}`, 90, `w${i}`), "wait");
  failNext(true);
  p.answered("a");
  assert.equal(p.inFlight, 0);
  assert.equal(p.waiting, 10_000, "the first stays first, for the next line");
  failNext(false);
  const back = p.reset(true);
  assert.equal(back[0]!.key, "w0");
  assert.deepEqual(sent, []);
});

test("on: one that can never fit is refused before it goes; a send that fails holds nothing; a new line starts afresh", () => {
  const { p, sent, failNext } = pacer();
  p.reset(true);
  assert.equal(p.tooLarge(151), true);
  assert.equal(p.offer("huge", 151, "huge"), "too_large");
  assert.equal(p.inFlight, 0);
  assert.equal(p.waiting, 0);
  assert.equal(p.offer("a", 90, "a"), "go");
  assert.equal(p.offer("b", 90, "b"), "wait");
  failNext(true);
  p.answered("a");
  assert.equal(p.inFlight, 0, "b could not go: nothing held for it");
  assert.equal(p.waiting, 1, "b stays first");
  failNext(false);
  assert.equal(p.offer("c", 90, "c"), "wait", "behind b");
  p.unsent("nobody");
  const back = p.reset(false);
  assert.deepEqual(back.map((t) => t.key), ["b", "c"], "what waited is given back, in order");
  assert.equal(p.inFlight, 0);
  assert.equal(p.on, false);
  p.answered("b");
  assert.deepEqual(sent, [], "nothing goes after a reset");
  // A send that fails as it is offered holds nothing for it, and frees nothing sent before it.
  p.reset(true);
  assert.equal(p.offer("x", 40, "x"), "go");
  assert.equal(p.offer("y", 40, "y"), "go");
  p.unsent("y");
  assert.equal(p.inFlight, 40);
});

test("a turn withdrawn never goes, and what it held back does", () => {
  const sent: string[] = [];
  const p = new Pacer<string>((t) => (sent.push(t.key), true), 100, 150, 10, () => new Set());
  p.reset(true);
  assert.equal(p.offer("a", 90, "a"), "go");
  assert.equal(p.offer("b", 90, "b"), "wait");
  assert.equal(p.offer("c", 40, "c"), "wait", "behind b");
  assert.equal(p.withdraw("a"), false, "gone already");
  assert.equal(p.withdraw("nobody"), false);
  assert.equal(p.withdraw("b"), true);
  p.answered("a");
  assert.deepEqual(sent, ["c"]);
  assert.equal(p.waiting, 0);
});

test("a turn dropped as its room came holds nothing, passed nothing, and lets the next go", () => {
  const sent: string[] = [];
  const p = new Pacer<string>((t) => (t.item === "late" ? "dropped" : (sent.push(t.key), true)), 100, 150, 10, () => new Set());
  p.reset(true);
  assert.equal(p.offer("a", 150, "a"), "go");
  for (const [key, cost] of [["b", 90], ["c", 5], ["d", 5], ["e", 90]] as const) assert.equal(p.offer(key, cost, key === "b" || key === "c" ? "late" : key), "wait");
  p.answered("a");
  assert.deepEqual(sent, ["d", "e"]);
  assert.deepEqual([p.waiting, p.inFlight], [0, 95]);
});

test("a project's picture is sent from memory only: never kept on the device, never sent again after a reload", async () => {
  assert.equal(keptOffDevice("picture.upload", { data: "AAAA" }), true);
  assert.equal(keptOffDevice("thread.cua_takeover", { thread: "thr_1", mode: "human" }), true, "never pressed again after a reload");
  assert.equal(keptOffDevice("attachment.upload", { data: "AAAA" }), true);
  assert.equal(keptOffDevice("project.set_icon", { project: "p", icon: { kind: "picture", at: "sha256:00" } }), false);
  const disk = new IdbDisk("kept-off-picture");
  const made = Date.now();
  await disk.putCommand({ n: 1, id: "c1", name: "picture.upload", args: { data: "A".repeat(1_000) }, made });
  await disk.putCommand({ n: 2, id: "c2", name: "thread.rename", args: { thread: "t", title: "x" }, made });
  assert.deepEqual((await disk.loadOutbox()).map((c) => c.name), ["thread.rename"]);
  await disk.replaceOutbox([
    { n: 3, id: "c3", name: "picture.upload", args: { data: "AAAA" }, made },
    { n: 4, id: "c4", name: "thread.rename", args: { thread: "t", title: "y" }, made },
  ]);
  assert.deepEqual((await disk.loadOutbox()).map((c) => c.id), ["c4"]);
  disk.close();
});
