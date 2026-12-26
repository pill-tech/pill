// Pairing with another device, with no page (`home/pair.ts`, `home/usePairing.ts`): every fault in its words, what is
// found before anything is sent, and the one state machine the sign-in page and the guide's connect screen share: a
// relay asked about before any line is opened, an approval that comes after Cancel, a second link while the first waits.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "./ts.mjs";

const KEY = "hpk_0123456789abcdef0123";
const RELAY_HUB = (() => {
  const v = JSON.parse(readFileSync(new URL("../../../vendor/pill-link/web/test/vectors.json", import.meta.url), "utf8"));
  return { k: v.hub_key, hub: v.hub_id };
})();
const seen = { fetched: [], lines: [], out: [] };
globalThis.fetch = async (url) => (seen.fetched.push(String(url)), new Response(JSON.stringify({ url: "/" }), { status: 200, headers: { "content-type": "application/json" } }));
globalThis.__sync = {
  pair: async (...a) => globalThis.__line(...a),
  pairRelay: async (parsed, name, within, about) => globalThis.__line(parsed.relayUrl, parsed.token, name, parsed.hubKey, within, about),
  signOutDevice: async (url, d) => (seen.out.push([url, d.device, d.token]), true),
};
Object.defineProperty(globalThis, "location", { value: { protocol: "http:", origin: "http://127.0.0.1:7640", href: "http://127.0.0.1:7640/", host: "127.0.0.1:7640", pathname: "/" }, configurable: true });
console.warn = () => {};

const cleanups = [];
globalThis.__solid = { createSignal: (v) => [() => v, (n) => (v = typeof n === "function" ? n(v) : n)], onCleanup: (f) => cleanups.push(f) };
const SYNC = [
  'import { isLanHost, isLoopbackHost, isTailnetHost, pageIsSecure, withScheme } from "../../../sync/src/routes";',
  'import { PairLinkError, parsePairLink, relayLineUrl } from "../../../sync/src/relay";',
  "class PairError extends Error { constructor(m, refused, aborted = false) { super(m); this.refused = refused; this.aborted = aborted; } }",
  "globalThis.__PairError = PairError;",
  "const { pair, pairRelay, signOutDevice } = globalThis.__sync, relaySocket = () => null;",
].join("\n");
const [P, U, W, A] = await loadMany(["home/pair", "home/usePairing", "shell/workspace", "onboarding/flow/approved"], {
  "solid-js": "const { createSignal, onCleanup } = globalThis.__solid;",
  "@pill/sync": SYNC,
  "../platform": "const isConnectOnly = () => globalThis.__phone === true;",
});
const reset = () => (seen.fetched.length = seen.lines.length = seen.out.length = 0);
const tick = (ms = 5) => new Promise((r) => setTimeout(r, ms));

test("every fault says what is wrong and what to do, in one line and with no word of ours", () => {
  const said = {
    unreachable: "No answer. Check that Pill is open on your other device.",
    invalid: "That isn't a pairing link.",
    badLink: "Part of the link is missing. Copy it again.",
    missing: "No Pill at this address.",
    wrong: "No Pill at this address.",
    notPaired: "Found it. Now paste the pairing link from that device.",
    unpaired: "This link was used or has expired. Copy a new one.",
    elsewhere: "This link is for a different device. Copy a new one.",
    denied: "Denied on your other device.",
    late: "Not approved in time. Copy a new link.",
    throttled: "Too many tries. Wait a minute.",
    nearOnly: "This link only works on the computer it came from. There, choose pill.link, then copy the new link.",
    ownLink: "This link is from this browser. Copy one from your other device.",
    notSaved: "Couldn't save the sign-in on this browser. Your other device approved it, so no new link is needed.",
    notLeft: "Couldn't sign this browser out. It is still signed in to Pill on this computer.",
  };
  for (const [fault, words] of Object.entries(said)) {
    assert.equal(P.saidOf(fault), words, fault);
    assert.doesNotMatch(words, /\b(hub|node|client|local|daemon|token|mode|relay)\b/i, fault);
  }
  assert.deepEqual(P.saidApart("late"), { head: "Not approved in time", rest: "Copy a new link." });
  assert.deepEqual(P.saidApart("notSaved"), { head: "Couldn't save the sign-in on this browser", rest: "Your other device approved it, so no new link is needed." });
  assert.deepEqual(P.saidApart("notLeft"), { head: "Couldn't sign this browser out", rest: "It is still signed in to Pill on this computer." });
  assert.deepEqual(P.saidApart("denied"), { head: "Denied on your other device", rest: "" });
  // The field keeps what may be tried again, and is emptied of what is spent.
  const emptied = ["notPaired", "unpaired", "elsewhere", "denied", "late", "nearOnly", "ownLink"];
  for (const fault of Object.keys(said)) assert.equal(P.linkSpent(fault), emptied.includes(fault), fault);
});

test("a link that only works near is told by its address, one of this Pill's own by its key", () => {
  const near = (at, k = KEY) => P.nearOnly({ k, t: "t" }, at);
  for (const at of ["http://127.0.0.1:7420", "https://localhost:7420", "http://[::1]:7420"]) assert.equal(near(at), "here", at);
  for (const at of ["http://192.168.1.20:7420", "http://10.0.0.4", "http://studio.local:7420", "http://studio:7420"]) assert.equal(near(at), "network", at);
  for (const at of ["https://192.168.1.20:7420", "http://100.64.0.10:7420", "https://mac.tail1.ts.net", "https://pill.example.com"]) assert.equal(near(at), null, at);
  assert.equal(near("https://pill.link", RELAY_HUB.k), null);
  assert.ok(P.madeBy({ k: KEY, t: "t" }, [undefined, KEY]) && P.madeBy({ k: RELAY_HUB.k, t: "t" }, [KEY, RELAY_HUB.k]));
  assert.ok(!P.madeBy({ k: KEY, t: "t" }, [null, undefined, "", "hpk_other"]));
});

/** A pairing whose line answers when told to. */
function machine() {
  const got = [];
  const p = U.usePairing({ paired: (c) => got.push(c) });
  return { p, got };
}
function lineOf() {
  const held = [];
  globalThis.__line = (url, token, _name, key, _within, about) =>
    new Promise((resolve, reject) => {
      seen.lines.push(token);
      about.signal.addEventListener("abort", () => (held.aborted = (held.aborted ?? 0) + 1));
      about.onWaiting({ request: "r", expiresAt: 1234 });
      held.push({ url, token, approve: (n = 1) => resolve({ token: `pd_${n}`, device: `dev_${n}`, hub_key: key }), refuse: (why) => reject(new globalThis.__PairError(why, true)), about, key });
    });
  return held;
}
const AT = "https://studio.example";
const link = (t = "a") => ({ k: KEY, t });

test("it connects, waits until the other device's own time, and is approved once", async () => {
  reset();
  const held = lineOf();
  const { p, got } = machine();
  assert.equal(p.stage().at, "rest");
  p.start(link(), AT);
  assert.equal(p.stage().at, "connecting");
  await tick();
  assert.deepEqual(p.stage(), { at: "waiting", expiresAt: 1234 });
  held[0].approve();
  await tick();
  assert.equal(p.stage().at, "paired");
  assert.deepEqual(got.map((c) => [c.device, c.token]), [["dev_1", "pd_1"]]);
  p.again();
  await tick();
  assert.equal(seen.lines.length, 1, "the link is forgotten once it paired");
});

test("Cancel, then an approval: nothing signs in, and the device it made is signed out there", async () => {
  for (const way of ["answered", "dropped"]) {
    reset();
    const held = lineOf();
    const { p, got } = machine();
    p.start(link(), AT);
    await tick();
    assert.equal(p.cancel(), true);
    assert.equal(p.stage().at, "rest");
    assert.equal(held.aborted, 1, "its line is told at once");
    if (way === "answered") held[0].approve();
    else held[0].about.onDropped({ token: "pd_1", device: "dev_1", hub_key: KEY });
    await tick();
    assert.deepEqual(got, [], way);
    assert.equal(p.stage().at, "rest", way);
    assert.deepEqual(seen.out, [["wss://studio.example/", "dev_1", "pd_1"]], way);
    p.again();
    await tick();
    assert.equal(seen.lines.length, 1, "the link is gone");
  }
});

test("a second link while the first waits: the first is given up and its approval signs nothing in", async () => {
  reset();
  const held = lineOf();
  const { p, got } = machine();
  p.start(link("a"), AT);
  await tick();
  p.start(link("b"), AT);
  await tick();
  assert.deepEqual(seen.lines, ["a", "b"]);
  held[0].approve(1);
  await tick();
  assert.deepEqual(got, []);
  held[1].approve(2);
  await tick();
  assert.deepEqual(got.map((c) => c.device), ["dev_2"]);
  assert.deepEqual(seen.out.map((o) => o[1]), ["dev_1"]);
});

test("the screen going gives it up as Cancel does", async () => {
  reset();
  const held = lineOf();
  cleanups.length = 0;
  const { p, got } = machine();
  p.start(link(), AT);
  await tick();
  cleanups.forEach((f) => f());
  held[0].approve();
  await tick();
  assert.deepEqual([got, seen.out.map((o) => o[1])], [[], ["dev_1"]]);
});

test("another relay is asked about before any line is opened, and once", async () => {
  reset();
  const held = lineOf();
  const { p, got } = machine();
  const raw = `https://relay.harbour.example/pair/${RELAY_HUB.hub}#k=${RELAY_HUB.k}&t=pd_x`;
  p.start({ k: RELAY_HUB.k, t: "pd_x", raw }, "https://relay.harbour.example");
  await tick(20);
  assert.deepEqual(p.stage(), { at: "confirm", relay: { relay: "https://relay.harbour.example", hub: RELAY_HUB.hub } });
  assert.deepEqual([seen.lines, seen.fetched], [[], []], "nothing is sent");
  p.confirm();
  await tick(20);
  assert.equal(p.stage().at, "waiting");
  held[0].approve();
  await tick();
  assert.equal(got[0].relayUrl, "https://relay.harbour.example");
  // pill.link itself: no question.
  p.start({ k: RELAY_HUB.k, t: "pd_y", raw: `https://pill.link/pair/${RELAY_HUB.hub}#k=${RELAY_HUB.k}&t=pd_y` }, "https://pill.link");
  await tick(20);
  assert.equal(p.stage().at, "waiting");
  p.cancel();
});

test("what the hub refuses is said, and only what may work again is tried again", async () => {
  for (const [why, fault] of [["this screen was denied", "denied"], ["not approved in time", "late"], ["too many tries", "throttled"], ["the link is for another hub", "elsewhere"], ["the link expired", "unpaired"]]) {
    reset();
    const held = lineOf();
    const { p } = machine();
    p.start(link(), AT);
    await tick();
    held[0].refuse(why);
    await tick();
    assert.equal(p.fault(), fault);
    p.again();
    await tick();
    assert.equal(seen.lines.length, P.linkSpent(fault) ? 1 : 2, fault);
    p.cancel();
  }
});

test("paired and not kept: said, taken up again with no link, never paired again", async () => {
  reset();
  const held = lineOf();
  const { p, got } = machine();
  p.start(link(), AT);
  await tick();
  held[0].approve();
  await tick();
  p.fail("notSaved");
  assert.equal(p.fault(), "notSaved");
  p.again();
  await tick();
  assert.equal(p.fault(), "notSaved", "there is no link to try");
  p.resume();
  assert.equal(p.stage().at, "paired");
  assert.deepEqual([seen.lines.length, got.length], [1, 1]);
});

test("an address in place of a link: found, it asks for the link; a phone's own address is never asked", async () => {
  reset();
  const { p } = machine();
  p.look("https://studio.example");
  await tick();
  assert.equal(p.fault(), "notPaired");
  assert.deepEqual(seen.fetched, ["https://studio.example/pill.json"]);
  reset();
  globalThis.__phone = true;
  assert.equal(await P.pairWith(link(), "http://127.0.0.1:7420"), "nearOnly");
  globalThis.__phone = false;
  assert.deepEqual([seen.fetched, seen.lines], [[], []]);
});

test("a hub that names another address as its own, or its own in the clear, is given no line, nor the link's token", async () => {
  const answers = globalThis.fetch;
  try {
    for (const [url, right] of [
      ["wss://evil.example/", false],
      ["//evil.example/", false],
      ["wss://studio.example:8443/", false],
      ["ws://studio.example/", false],
      ["http://studio.example/", false],
      ["wss://me:pw@studio.example/", false],
      ["http://[", false],
      ["wss://studio.example/feed", true],
    ]) {
      globalThis.fetch = async () => new Response(JSON.stringify({ url }), { status: 200, headers: { "content-type": "application/json" } });
      reset();
      const held = lineOf();
      // The one way the sign-in page and the guide's connect screen pair by a link.
      const { p, got } = machine();
      p.start(link(), AT);
      await tick();
      assert.deepEqual([p.fault(), seen.lines.length], right ? [null, 1] : ["wrong", 0], url);
      if (right) held[0].approve();
      await tick();
      assert.deepEqual(got.map((c) => c.url), right ? [url] : [], url);
      // And an address asked with no link, whose answer would bring a token of its own.
      globalThis.fetch = async () => new Response(JSON.stringify({ url, token: "pd_z" }), { status: 200, headers: { "content-type": "application/json" } });
      const asked = await P.ask(AT);
      assert.deepEqual(asked, right ? { url, token: "pd_z" } : "wrong", url);
    }
  } finally {
    globalThis.fetch = answers;
  }
});

test("the second press of a double one gives nothing up; a key's does", async () => {
  reset();
  lineOf();
  const { p } = machine();
  p.start(link(), AT);
  await tick();
  assert.equal(p.cancel({ detail: 1, timeStamp: performance.now() }), false);
  assert.equal(p.stage().at, "waiting");
  assert.equal(p.cancel({ detail: 0, timeStamp: performance.now() }), true);
});

test("this device in words", () => {
  assert.equal(W.thisWord(true, { platform: "MacIntel" }), "this Mac");
  assert.equal(W.thisWord(true, { platform: "Win32" }), "this PC");
  assert.equal(W.thisWord(true, { platform: "Linux x86_64" }), "this computer");
  assert.equal(W.thisWord(false, { platform: "MacIntel" }), "this browser");
  assert.equal(W.capital("this Mac"), "This Mac");
});

/** An approval whose opening ends when told to. */
function opening() {
  const did = [];
  let end;
  const a = A.approval({ open: (got) => (did.push(`open ${got}`), new Promise((resolve, reject) => (end = { resolve, reject }))), drop: (got) => did.push(`drop ${got}`), failed: (why) => did.push(why), broke: "notSaved" });
  a.hold("dev_1");
  return { a, did, end: () => end };
}

test("left while it is being opened: how that ends decides, and a sign-in that took is never signed out", async () => {
  // Opened, whether the screen is there or gone.
  for (const leaves of [false, true]) {
    const { a, did, end } = opening();
    const open = a.open();
    if (leaves) a.leave();
    assert.deepEqual(did, ["open dev_1"], "nothing is let go of meanwhile");
    end().resolve(null);
    await open;
    a.leave();
    assert.deepEqual(did, ["open dev_1"]);
  }
  // Not opened, and nobody is there to try again.
  const gone = opening();
  const open = gone.a.open();
  gone.a.leave();
  gone.end().resolve("notSaved");
  await open;
  gone.a.leave();
  assert.deepEqual(gone.did, ["open dev_1", "drop dev_1"], "once");
});

test("not opened: said, tried again with the same sign-in, and let go of when the screen is left", async () => {
  const { a, did, end } = opening();
  let open = a.open();
  void a.open();
  assert.deepEqual(did, ["open dev_1"], "one at a time");
  end().resolve("notLeft");
  await open;
  open = a.open();
  end().reject(new Error("no answer"));
  await open;
  assert.deepEqual(did, ["open dev_1", "notLeft", "open dev_1", "notSaved"]);
  a.leave();
  await a.open();
  assert.deepEqual(did.slice(4), ["drop dev_1"]);
  // Left before any of it.
  const early = opening();
  early.a.leave();
  await early.a.open();
  assert.deepEqual(early.did, ["drop dev_1"]);
});

test("a browser signed out here: a no is one at once, a lost answer is the line's end to say, and no timer is left", async () => {
  const timers = new Set();
  const { setTimeout: set, clearTimeout: clear } = globalThis;
  globalThis.setTimeout = (f, ms, ...a) => {
    const t = set((...x) => (timers.delete(t), f(...x)), ms, ...a);
    timers.add(t);
    return t;
  };
  globalThis.clearTimeout = (t) => (timers.delete(t), clear(t));
  const took = async (...a) => {
    const t0 = performance.now();
    return [await A.leftIt(...a), performance.now() - t0];
  };
  try {
    const no = () => false;
    assert.equal((await took(Promise.resolve({ ok: true }), no))[0], true);
    const refused = await took(Promise.resolve({ ok: false }), no);
    assert.equal(refused[0], false);
    assert.ok(refused[1] < 1000, `a refusal took ${refused[1]} ms`);
    assert.equal((await took(Promise.resolve({ ok: false }), () => true))[0], true, "signed out all the same");
    assert.equal((await took(Promise.resolve({ ok: false, rejected: { why: "signed_out" } }), no))[0], true, "the line ended before the hub's yes came");
    assert.equal((await took(Promise.resolve({ ok: false, rejected: { why: "not_allowed" } }), no))[0], false);
    let over = false;
    set(() => (over = true), 150);
    assert.equal((await took(Promise.reject(new Error("the line dropped")), () => over))[0], true);
    assert.equal((await took(Promise.reject(new Error("the line dropped")), no, 200))[0], false);
    assert.equal((await took(new Promise(() => {}), no, 200))[0], false);
    await new Promise((r) => set(r, 250));
    assert.equal(timers.size, 0, "none is left running");
  } finally {
    Object.assign(globalThis, { setTimeout: set, clearTimeout: clear });
  }
});

test("moved to the other device's Pill, unless another tab signed this browser in elsewhere meanwhile", async () => {
  const run = async (another, drop = async () => true) => {
    const did = [];
    await A.moveTo("got", another, { hold: (g) => did.push(`hold ${g}`), drop: (g) => (did.push(`drop ${g}`), drop()), reload: () => did.push("reload") }, 50);
    return did;
  };
  assert.deepEqual(await run(false), ["hold got", "reload"]);
  assert.deepEqual(await run(true), ["drop got", "reload"], "that tab's pairing is not written over");
  assert.deepEqual(await run(true, () => Promise.reject(new Error("away"))), ["drop got", "reload"]);
  assert.deepEqual(await run(true, () => new Promise(() => {})), ["drop got", "reload"], "never held up");
});
