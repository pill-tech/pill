// When the store's rating sheet is asked for (`reviewPrompt.ts`), and when it is not. What the app does with the request is
// `platform.test.mjs`'s, and the apps' own sides are pill/mobile's `review-contract.test.mjs`'s.

import { afterEach, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "../../test/ts.mjs";

const DAY = 24 * 60 * 60 * 1000;
const KEY = "pill.review-prompt.v1";
const OK = { ok: true };
const batch = (answered, ...left_asks) => ({ ok: true, output: { kind: "batch", answered, left: left_asks.length, ...(left_asks.length && { left_asks }) } });
/** What a batch sends: an answer to a part of each of `asks`. */
const named = (...asks) => ({ answers: asks.map((ask, i) => ({ ask, part: `p${i}`, value: { kind: "yes" } })) });
const WELL = { hub: { url: "wss://hub" }, status: { line: "open", ready: true }, version: "1.0.6" };

const was = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
const stand = (value) => Object.defineProperty(globalThis, "localStorage", { configurable: true, ...value });
let disk;
beforeEach(() => {
  disk = new Map();
  stand({ value: { getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, String(v)) } });
});
afterEach(() => {
  if (was) Object.defineProperty(globalThis, "localStorage", was);
  else delete globalThis.localStorage;
});
const state = () => JSON.parse(disk.get(KEY) ?? "null");
const keep = (s) => disk.set(KEY, JSON.stringify({ actions: 0, lastPromptAt: null, lastPromptVersion: null, ...s }));

/** The app opened: a module of its own, so nothing was asked yet. `says` is the store's answer. */
async function open({ kind = "ios", says = true, review } = {}) {
  const m = await load("platform/reviewPrompt");
  const s = { m, asks: 0, now: 1_800_000_000_000, at: WELL };
  const request = async () => {
    s.asks++;
    if (says instanceof Error) throw says;
    return typeof says === "function" ? says() : says;
  };
  m.reviewOn(() => ({ kind, review: review === undefined ? { request } : review }));
  // `answer` left out is one the hub took; given as undefined, it is a command that was never sent.
  s.act = (name = "ask.answer", ...answer) => m.recordDelightAction(name, { ask: "ask_1", part: "p0" }, answer.length ? answer[0] : Promise.resolve(OK), () => s.at, () => s.now);
  s.many = (args, answer) => m.recordDelightAction("ask.answer_many", args, Promise.resolve(answer), () => s.at, () => s.now);
  s.times = async (n) => { for (let i = 0; i < n; i++) await s.act(); };
  return s;
}

test("each opening is a module of its own here, or the rest of this file proves nothing", async () => {
  assert.notEqual((await open()).m, (await open()).m);
});

test("the third that went through asks, once, and what was asked is kept", async () => {
  for (const kind of ["ios", "android"]) {
    disk.clear();
    const s = await open({ kind });
    await s.act("ask.answer");
    await s.many(named("ask_1", "ask_2"), batch(2));
    assert.deepEqual([s.asks, state()], [0, { actions: 2, lastPromptAt: null, lastPromptVersion: null }]);
    await s.act("thread.steer");
    assert.deepEqual([s.asks, state()], [1, { actions: 3, lastPromptAt: s.now, lastPromptVersion: "1.0.6" }]);
    await s.times(5);
    assert.equal(s.asks, 1, "not again this session");
    assert.equal(state().actions, 8);
  }
  assert.deepEqual([...disk.keys()], [KEY], "one key, and nothing else is kept");
});

test("they are counted over every session", async () => {
  await (await open()).times(2);
  const s = await open();
  await s.act();
  assert.equal(s.asks, 1);
});

test("only an answer or a steer the hub took counts", async () => {
  const s = await open();
  for (const name of ["thread.send", "ask.withdraw", "ask.take_back", "thread.archive", "ask.answer.x"]) await s.act(name);
  for (const answer of [Promise.resolve({ ok: false, rejected: { why: "gone" } }), Promise.reject(new Error("no line")), Promise.resolve(null), Promise.resolve({ ok: "true" }), undefined]) await s.act("ask.answer", answer);
  assert.deepEqual([s.asks, state()], [0, null]);
});

test("several answered at once count as one where the hub took any, not where all were left to answer one by one", async () => {
  const s = await open();
  const two = named("ask_1", "ask_2");
  for (const [args, answer] of [
    [two, batch(0, "ask_1", "ask_2")],
    // Two parts of the one ask it left are one ask left.
    [named("ask_1", "ask_1"), batch(0, "ask_1")],
    [two, { ...batch(2), ok: false }],
    // Not a batch's answer, or nothing known to have been sent.
    [two, OK],
    [two, { ok: true, output: null }],
    [{}, batch(0)],
    [{ answers: null }, batch(0)],
  ]) await s.many(args, answer);
  assert.deepEqual([s.asks, state()], [0, null]);
  await s.many(two, batch(1, "ask_2"));
  assert.equal(state().actions, 1, "one action, some left or not");
  await s.many(named("ask_1", "ask_2", "ask_3"), batch(3));
  assert.equal(state().actions, 2, "and one however many it settled");
});

test("a batch that part answers an ask, or changes one answered before, counts as that answer sent alone does", async () => {
  const s = await open();
  await s.act("ask.answer");
  assert.equal(state().actions, 1);
  // The hub's `answered` counts an ask answered now and not before, so it says 0 of both.
  await s.many(named("ask_1"), batch(0));
  assert.equal(state().actions, 2);
  await s.many(named("ask_1", "ask_2"), batch(0, "ask_2"));
  assert.deepEqual([s.asks, state().actions], [1, 3], "and where another was left");
});

test("it waits for the hub's answer, and holds nothing up", async () => {
  keep({ actions: 2 });
  const s = await open();
  let take;
  const done = s.act("ask.answer", new Promise((r) => (take = r)));
  await new Promise((r) => setTimeout(r, 5));
  assert.deepEqual([s.asks, state().actions], [0, 2]);
  take(OK);
  await done;
  assert.equal(s.asks, 1);
});

test("a hub that is not there, or not well, is no time to ask", async () => {
  const s = await open();
  keep({ actions: 9 });
  for (const at of [
    { ...WELL, hub: null },
    { ...WELL, status: null },
    { ...WELL, status: undefined },
    { ...WELL, status: { line: "connecting", ready: true } },
    { ...WELL, status: { line: "open", ready: false } },
    { ...WELL, status: { line: "open", ready: true, why: "signed out" } },
  ]) {
    s.at = at;
    await s.act();
    assert.equal(s.asks, 0, JSON.stringify(at));
  }
  // None of those was the session's one.
  s.at = WELL;
  await s.act();
  assert.equal(s.asks, 1);
});

test("once for a version, and once in 90 days", async () => {
  const now = 1_800_000_000_000;
  for (const [what, before, asks] of [
    ["the same version, however long ago", { lastPromptAt: now - 400 * DAY, lastPromptVersion: "1.0.6" }, 0],
    ["another version, a day too soon", { lastPromptAt: now - 89 * DAY, lastPromptVersion: "1.0.5" }, 0],
    ["another version, a moment too soon", { lastPromptAt: now - 90 * DAY + 1, lastPromptVersion: "1.0.5" }, 0],
    ["another version, 90 days on", { lastPromptAt: now - 90 * DAY, lastPromptVersion: "1.0.5" }, 1],
    ["a clock set back since", { lastPromptAt: now + DAY, lastPromptVersion: "1.0.5" }, 0],
  ]) {
    keep({ actions: 9, ...before });
    const s = await open();
    await s.act();
    assert.equal(s.asks, asks, what);
    assert.deepEqual(state(), asks ? { actions: 10, lastPromptAt: now, lastPromptVersion: "1.0.6" } : { actions: 10, ...before }, what);
  }
});

test("a store that did not take it uses nothing up, and is asked again after the next that counts, until it does", async () => {
  for (const says of [false, undefined, "true", new Error("refused")]) {
    keep({ actions: 2 });
    let took = false;
    const s = await open({
      kind: "android",
      says: () => {
        if (took) return true;
        if (says instanceof Error) throw says;
        return says;
      },
    });
    await s.act();
    assert.deepEqual([s.asks, state()], [1, { actions: 3, lastPromptAt: null, lastPromptVersion: null }], String(says));
    // Only by something that counts.
    await s.act("thread.send");
    assert.equal(s.asks, 1, String(says));
    await s.act();
    assert.deepEqual([s.asks, state()], [2, { actions: 4, lastPromptAt: null, lastPromptVersion: null }], String(says));
    // Back in front.
    took = true;
    await s.act();
    assert.deepEqual([s.asks, state()], [3, { actions: 5, lastPromptAt: s.now, lastPromptVersion: "1.0.6" }], String(says));
    await s.times(3);
    assert.equal(s.asks, 3, String(says));
  }
});

test("one it took is not asked for again this session, though that could not be kept", async () => {
  keep({ actions: 2 });
  const s = await open({
    says: () => {
      stand({ value: { getItem: (k) => disk.get(k) ?? null, setItem: () => { throw new Error("QuotaExceededError"); } } });
      return true;
    },
  });
  await s.act();
  stand({ value: { getItem: (k) => disk.get(k) ?? null, setItem: (k, v) => void disk.set(k, String(v)) } });
  await s.times(3);
  assert.deepEqual([s.asks, state().lastPromptAt], [1, null]);
});

test("two at once ask once, and what was counted meanwhile is kept", async () => {
  keep({ actions: 2 });
  let shut;
  const s = await open({ says: () => new Promise((r) => (shut = r)) });
  const first = s.act();
  await new Promise((r) => setTimeout(r, 5));
  await s.times(2);
  assert.equal(s.asks, 1);
  shut(true);
  await first;
  assert.deepEqual(state(), { actions: 5, lastPromptAt: s.now, lastPromptVersion: "1.0.6" });
});

test("a browser, the desktop app and an app with no such thing keep nothing and ask nothing", async () => {
  for (const over of [{ kind: "web" }, { kind: "desktop" }, { review: null }, { review: {} }]) {
    const s = await open(over);
    await s.times(5);
    assert.deepEqual([s.asks, disk.size], [0, 0], JSON.stringify(over));
  }
  // Nor before the app has said what it runs on.
  const m = await load("platform/reviewPrompt");
  for (let i = 0; i < 5; i++) await m.recordDelightAction("ask.answer", {}, Promise.resolve(OK), () => WELL);
  assert.equal(disk.size, 0);
});

test("storage that is off, or full, is no sheet and no error", async () => {
  const s = await open();
  stand({ get: () => { throw new Error("SecurityError"); } });
  await s.times(4);
  stand({ value: { getItem: () => JSON.stringify({ actions: 9 }), setItem: () => { throw new Error("QuotaExceededError"); } } });
  await s.times(4);
  assert.equal(s.asks, 0);
});

test("what is kept and is not one is read as none", async () => {
  for (const text of ["", "{", "null", "7", "[]", '{"actions":"9"}', '{"actions":-4}', '{"actions":1.5}', '{"actions":1e99}']) {
    disk.set(KEY, text);
    const s = await open();
    await s.act();
    assert.deepEqual([s.asks, state()], [0, { actions: 1, lastPromptAt: null, lastPromptVersion: null }], text);
  }
});

test("nothing of it leaves the device, and nothing of Pill's is drawn", () => {
  const src = readFileSync(new URL("./reviewPrompt.ts", import.meta.url), "utf8").replace(/^\s*(?:\/\/|\*|\/\*).*$/gm, "");
  assert.doesNotMatch(src, /\bfetch\b|sendBeacon|WebSocket|XMLHttpRequest|\bsend\(|\btoast\b|\bconfirm\(|\balert\(|document\b|telemetry|analytics/i);
  // Types alone from elsewhere, so the data layer that calls it loads nothing more.
  for (const [line] of src.matchAll(/^import .*$/gm)) assert.match(line, /^import type /);
});
