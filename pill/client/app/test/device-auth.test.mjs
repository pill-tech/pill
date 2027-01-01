// A browser that keeps no token of its hub (`shell/deviceAuth.ts`, the feature `web_token_hardening`): moved off the one
// in `localStorage` once what stands in for it was tried, left as it was where anything fails, at one with its other
// tabs, and rid of all of it as it signs out. With no page: the browser's own keys, a store and a hub made up here.

import "../../sync/node_modules/fake-indexeddb/auto/index.mjs";
import { afterEach, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

// The sync package's module is compiled with them, so its store is the one they write.
const [D, L, C, A, S] = await loadMany(["shell/deviceAuth", "shell/link", "hubConfig", "../../sync/src/browserKeys", "../../sync/src/deviceAuth"], { "@pill/sync": 'import { directRoute, isE2eKey, isHubKey, kindOfFeed, rankOf, relayRoute, wayOf } from "../../sync/src/routes";' });
const { Tries, harden, sealFresh, keepsInBrowser, sweepKeys, watchHarden } = D;
const { HUB_KEY, SIGN_OUT_DATABASES, authIn, forgetDevice, forgetHub, holdHub, isMark, keepHub, markOf, noteDevice, openHub, resetHubForTest, signInAgain, signOutHere, unsealed } = L;
const { migrate } = C;

const HERE = "https://hub.example.com";
const TOKEN = "the-devices-own-token";
const DEVICE = "dev_01JD0000000000000000000016";
const PAIRED = { url: "wss://hub.example.com/", token: TOKEN, device: DEVICE };
const RELAYED = { url: "https://pill.link/pair/h1", token: TOKEN, device: DEVICE, mode: "relay", relayUrl: "https://pill.link", hubId: "h1", hubKey: "A".repeat(43) };

let kept;
const asked = [];
const realFetch = globalThis.fetch;
beforeEach(async () => {
  // Another browser each time: with none of the keys the one before kept.
  await A.dropKeysWhere(() => true);
  kept = new Map();
  globalThis.localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) };
  asked.length = 0;
  resetHubForTest();
});
afterEach(() => {
  globalThis.fetch = realFetch;
  delete globalThis.localStorage;
});

/**
 * The hub's `/session/…`: `cookies` false where the browser keeps none, so the cookie given never comes back; `status`,
 * what something between answers every one with.
 */
function hubSessions({ up = true, cookies = true, status = 0 } = {}) {
  let cookie = false;
  globalThis.fetch = async (url, init) => {
    const what = String(url).split("/").at(-1);
    asked.push({ url: String(url), token: init.headers["x-pill-token"] ?? null, bind: init.headers["x-pill-bind"] });
    if (!up) throw new TypeError("failed to fetch");
    if (status) return new Response("no", { status });
    if (what === "start") cookie = cookies;
    if (what === "end") return new Response("{}");
    return cookie || what === "start" ? new Response(JSON.stringify({ token: "pat_1" })) : new Response(JSON.stringify({ error: "no", session: "gone" }), { status: 401 });
  };
}

/** One tab: the config it reads and writes, and what its engine was told. */
function tab({ keeps = true, lost = [], given = null } = {}) {
  const t = { keys: [], tokens: [], writes: 0, told: 0, given, lost };
  t.with = {
    origin: HERE,
    read: () => migrate(unsealed(JSON.parse(kept.get(HUB_KEY) ?? "null"))),
    write: (c) => (t.writes++, holdHub(c), true),
    addDeviceKey: async (key, token) => (t.keys.push(key), t.tokens.push(token), keeps ? { name: `k${t.keys.length}`, hub: "hpk_1" } : null),
    setAuth: (a) => ((t.given = a), t.told++, (t.lost = [])),
    device: () => DEVICE,
    lost: () => t.lost,
    given: () => t.given,
  };
  return t;
}
const stored = () => JSON.parse(kept.get(HUB_KEY));
/** Every record of keys the browser holds. */
const records = () =>
  new Promise((resolve, reject) => {
    const open = indexedDB.open(A.AUTH_DATABASE, 1);
    open.onupgradeneeded = () => open.result.createObjectStore("devices", { keyPath: "id" });
    open.onerror = () => reject(open.error);
    open.onsuccess = () => {
      const got = open.result.transaction("devices").objectStore("devices").getAll();
      got.onsuccess = () => (open.result.close(), resolve(got.result));
    };
  });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const nothingPlain = () => assert.ok(!kept.get(HUB_KEY).includes(TOKEN), kept.get(HUB_KEY));

test("a browser signed in before, on its hub's own page: a session and a key, and no token left", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  const t = tab();
  assert.equal(await harden(t.with), true);
  nothingPlain();
  const auth = authIn(stored());
  assert.deepEqual([auth.device, auth.session, auth.key, auth.sealed], [DEVICE, { origin: HERE }, { name: "k1", hub: "hpk_1" }, true]);
  assert.equal(stored().token, "");
  assert.deepEqual(t.given, auth);
  assert.deepEqual(t.tokens, [TOKEN], "the hub keeps a key with the device's token alone");
  assert.deepEqual((await records()).filter((r) => r.device === DEVICE).map((r) => [r.id, r.key]), [[auth.id, auth.key]], "nothing left of how it was made");
  assert.deepEqual(asked.map((a) => [a.url, a.token]), [[`${HERE}/session/start`, TOKEN], [`${HERE}/session/token`, null]]);
  assert.equal(await A.openToken(await A.readKeys(auth.id)), TOKEN, "sealed, for a hub from before this");
  // Its next start reads a config that names the device and opens nothing, and there is nothing more to do.
  const again = migrate(JSON.parse(await openHub({ connectOnly: false })));
  assert.equal(again.token, markOf(auth));
  assert.ok(isMark(again.token));
  assert.equal(await harden(t.with), false);
  holdHub({ ...again, pinned: null });
  assert.equal(stored().token, "", "nor does a later write put the mark there");
});

test("through a relay there is no session to ask for: the key alone", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(RELAYED));
  assert.equal(await harden(tab().with), true);
  nothingPlain();
  assert.equal(authIn(stored()).session, undefined);
  assert.equal(asked.length, 0, "the token is sent to no page's origin");
});

test("over plain http, with no WebCrypto, the session alone", async () => {
  const subtle = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(globalThis.crypto), "subtle");
  Object.defineProperty(globalThis.crypto, "subtle", { value: undefined, configurable: true });
  try {
    hubSessions();
    kept.set(HUB_KEY, JSON.stringify({ ...PAIRED, url: "ws://192.168.1.4:7420/" }));
    const t = tab();
    t.with.origin = "http://192.168.1.4:7420";
    assert.equal(await harden(t.with), true);
    nothingPlain();
    const auth = authIn(stored());
    assert.deepEqual([auth.session, auth.key, auth.sealed], [{ origin: "http://192.168.1.4:7420" }, undefined, undefined]);
  } finally {
    delete globalThis.crypto.subtle;
    assert.ok(subtle && globalThis.crypto.subtle);
  }
});

test("where nothing can stand in for it the token stays, and the browser signed in", async () => {
  for (const [why, sessions, keeps] of [["not reached", { up: false }, false], ["cookies blocked, no key kept", { cookies: false }, false]]) {
    hubSessions(sessions);
    kept.set(HUB_KEY, JSON.stringify(PAIRED));
    assert.equal(await harden(tab({ keeps }).with), false, why);
    assert.equal(stored().token, TOKEN, why);
  }
  // Cookies blocked alone: the key does.
  hubSessions({ cookies: false });
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  assert.equal(await harden(tab().with), true);
  assert.deepEqual([authIn(stored()).session, !!authIn(stored()).key], [undefined, true]);
});

test("signed out while it was being moved: nothing is written back", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  const t = tab();
  t.with.addDeviceKey = async () => (kept.delete(HUB_KEY), { name: "k", hub: "hpk_1" });
  const before = (await records()).length;
  assert.equal(await harden(t.with), false);
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal((await records()).length, before, "nor is any key left behind");
});

test("an app from before this, as a hub rolled back serves it, reads a token it can say, and one that opens nothing", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  // That app's own `unsealed` (766f99b1), word for word; in a browser it holds no sealed token.
  const sealedToken = null;
  function unsealedBefore(v) {
    if (!sealedToken || !v || typeof v !== "object" || Array.isArray(v)) return v;
    const t = v.token;
    return typeof t === "string" && t ? v : { ...v, token: sealedToken };
  }
  const read = unsealedBefore(stored());
  // Its `upgraded` (main.tsx): one its `migrate` makes nothing of, for want of a token, goes on as it was read.
  const upgraded = { ...read, v: 2, cacheName: read.url, routes: [], pinned: null, keys: {} };
  // What its engine says first: a hello the hub reads, and answers with "not paired" (`feed.rs`'s test of an empty token).
  const hello = JSON.parse(JSON.stringify({ t: "hello", token: upgraded.token, have: {} }));
  assert.deepEqual([hello.token, "token" in hello], ["", true]);
  nothingPlain();
});

test("blocked cookies, or a proxy that refuses, are not asked again each minute: no request, no write, nothing told", async () => {
  for (const sessions of [{ cookies: false }, { status: 403 }]) {
    hubSessions(sessions);
    asked.length = 0;
    kept.set(HUB_KEY, JSON.stringify(PAIRED));
    const t = tab();
    const saw = watchHarden(t.with, 10);
    const up = { line: "open", device: DEVICE, features: ["feat:web_token_hardening"] };
    // As the engine does: told of a new way in, it says its status again.
    const setAuth = t.with.setAuth;
    t.with.setAuth = (a) => (setAuth(a), saw(up));
    saw(up);
    for (let i = 0; i < 200 && !t.told; i++) await sleep(5);
    assert.ok(authIn(stored()).key && !authIn(stored()).session, "its key does");
    const was = [asked.length, t.writes, t.told, t.keys.length];
    for (let i = 0; i < 20; i++) (await sleep(10), saw(up));
    assert.deepEqual([asked.length, t.writes, t.told, t.keys.length], was, JSON.stringify(sessions));
    saw({ ...up, line: "offline" });
  }
});

test("a way not to be had just now is tried again, less and less often; one refused, a day later", () => {
  const real = Date.now;
  let now = 1_000_000;
  Date.now = () => now;
  try {
    const tries = new Tries(60_000);
    assert.ok(tries.due("key") && tries.due("session"), "at once the first time");
    const waits = [];
    for (let i = 0; i < 8; i++) {
      tries.tried("key", "later");
      waits.push((tries.when("key") - now) / 60_000);
      now = tries.when("key");
    }
    assert.deepEqual(waits, [1, 2, 4, 8, 16, 32, 60, 60]);
    tries.tried("session", "refused");
    assert.equal(tries.when("session") - now, 86_400_000);
    assert.ok(tries.due("key") && !tries.due("session"), "each by itself");
  } finally {
    Date.now = real;
  }
});

test("a key the hub did not take leaves the one before it, and the sealed token, as they were", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const auth = authIn(stored());
  const before = await A.readKeys(auth.id);
  const signs = async (record) => Buffer.from(await crypto.subtle.sign(A.SIGNING, record.sign, new Uint8Array([1]))).length === 64;
  const words = kept.get(HUB_KEY);
  const t = tab({ keeps: false, lost: ["key"], given: auth });
  let meanwhile;
  const add = t.with.addDeviceKey;
  t.with.addDeviceKey = async (...a) => ((meanwhile = await A.readKeys(auth.id)), add(...a));
  assert.equal(await harden(t.with), false);
  assert.equal(t.keys.length, 1);
  for (const record of [meanwhile, await A.readKeys(auth.id)]) {
    assert.equal(record.at, before.at, "not written again");
    assert.equal(await A.openToken(record), TOKEN);
    assert.ok(await signs(record));
  }
  assert.equal(kept.get(HUB_KEY), words);
  assert.equal(t.told, 0);
  assert.deepEqual((await records()).filter((r) => r.device === DEVICE).map((r) => r.id), [auth.id]);
});

test("a key the hub took, its config not written: what the browser had stays, and the key is taken up later, not made again", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(RELAYED));
  await harden(tab().with);
  const auth = authIn(stored());
  const before = await A.readKeys(auth.id);
  const words = kept.get(HUB_KEY);
  const t = tab({ lost: ["key"], given: auth });
  const write = t.with.write;
  t.with.addDeviceKey = async () => (t.keys.push("k"), { name: "k-new", hub: "hpk_1" });
  t.with.write = () => (t.writes++, false);
  assert.equal(await harden(t.with), false);
  assert.deepEqual([t.keys.length, t.writes, t.told, kept.get(HUB_KEY)], [1, 1, 0, words]);
  const old = await A.readKeys(auth.id);
  assert.deepEqual([old.at, old.key], [before.at, auth.key], "its record is the one its config names, still");
  assert.equal(await A.openToken(old), TOKEN);
  // It signs in as its config says: refused by its old key, it has the token yet.
  const creds = new S.Credentials(auth);
  creds.refused("key");
  const line = { readyState: 1 };
  await creds.authorise(line, null);
  assert.deepEqual(S.authOf(line), { by: "token", token: TOKEN });
  // Tried again, and again with no room: no key after key at the hub.
  assert.equal(await harden(t.with), false);
  assert.equal(t.keys.length, 1);
  // The page loaded again long after, and swept as it starts: the key the hub holds is still there to be taken up.
  await sweepKeys(undefined, Date.now() + 2 * 3_600_000);
  const again = tab({ lost: ["key"], given: auth });
  again.with.addDeviceKey = t.with.addDeviceKey;
  again.with.write = write;
  assert.equal(await harden(again.with), true);
  assert.equal(t.keys.length, 1, "the very one, not another");
  const now = authIn(stored());
  assert.deepEqual([now.key, now.bind, now.sealed], [{ name: "k-new", hub: "hpk_1" }, auth.bind, true]);
  assert.notEqual(now.id, auth.id);
  assert.deepEqual(again.given, now);
  const held = (await records()).filter((r) => r.device === DEVICE);
  assert.deepEqual(held.map((r) => r.id), [now.id], "and only now is the one before let go of");
  assert.equal(await A.openToken(held[0]), TOKEN);
  nothingPlain();
});

test("the config not to be read as a key came: the key is let go of, and none the browser had", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const auth = authIn(stored());
  const t = tab({ lost: ["key"], given: auth });
  const { read, addDeviceKey } = t.with;
  t.with.addDeviceKey = async (...a) => ((t.with.read = () => null), addDeviceKey(...a));
  assert.equal(await harden(t.with), false);
  t.with.read = read;
  assert.deepEqual((await records()).filter((r) => r.device === DEVICE).map((r) => r.id), [auth.id]);
});

test("a tab not told yet that another replaced the key signs in all the same", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(RELAYED));
  await harden(tab().with);
  const was = authIn(stored());
  assert.equal(await harden(tab({ lost: ["key"], given: was }).with), true);
  assert.notEqual(authIn(stored()).id, was.id);
  assert.equal(await A.readKeys(was.id), null);
  const record = await A.readKeys(was.id, DEVICE);
  assert.equal(record.id, authIn(stored()).id);
  const creds = new S.Credentials({ ...was, key: undefined });
  const line = { readyState: 1 };
  await creds.authorise(line, null);
  assert.deepEqual(S.authOf(line), { by: "token", token: TOKEN });
});

test("a browser whose store was emptied says so once, and signs in by its session alone", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const auth = authIn(stored());
  await A.dropKeys(auth.id);
  const t = tab({ lost: ["key"], given: auth });
  const tries = new Tries(0);
  assert.equal(await harden(t.with, tries), true);
  const now = authIn(stored());
  assert.deepEqual([now.session, now.key, now.sealed], [{ origin: HERE }, undefined, undefined]);
  assert.deepEqual([t.writes, t.told, t.keys.length], [1, 1, 0], "no token, so no key to be had");
  assert.equal(await harden(t.with, tries), false);
  assert.equal(await harden(t.with), false, "nor on a page loaded again");
  assert.deepEqual([t.writes, t.told], [1, 1]);
});

test("a session lost and given again is told to the engine, with nothing to write", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const t = tab({ lost: ["session"], given: authIn(stored()) });
  assert.equal(await harden(t.with), true);
  assert.deepEqual([t.writes, t.told, t.lost], [0, 1, []]);
});

test("two tabs at once come to one device with one bind; a key replaced in one is taken by the other, not made again", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  const [a, b] = [tab(), tab()];
  await Promise.all([harden(a.with), harden(b.with)]);
  nothingPlain();
  assert.equal(new Set(asked.map((x) => x.bind)).size, 1);
  // The key was lost (the hub let it go), and one tab mended it.
  a.lost = ["key"];
  a.given = b.given = authIn(stored());
  assert.equal(await harden(a.with), true);
  b.lost = ["key"];
  const made = b.keys.length;
  assert.equal(await harden(b.with), true);
  assert.equal(b.keys.length, made, "it took the other's");
  assert.deepEqual(b.given, authIn(stored()));
});

test("a pairing just made is never written down plain", async () => {
  hubSessions();
  const got = await sealFresh({ ...PAIRED, hardens: true }, true, HERE);
  assert.ok(isMark(got.token) && !("hardens" in got));
  holdHub(got);
  nothingPlain();
  assert.deepEqual([got.auth.session, got.auth.sealed], [{ origin: HERE }, true]);
  const relayed = await sealFresh({ ...RELAYED, hardens: true }, true, "https://app.pill.link");
  assert.deepEqual([relayed.auth.session, relayed.auth.sealed], [undefined, true]);
  // A hub that does not offer it, and a phone or the desktop: as ever.
  assert.deepEqual(await sealFresh(PAIRED, true, HERE), PAIRED);
  assert.deepEqual(await sealFresh({ ...PAIRED, hardens: true }, false, HERE), PAIRED);
});

test("signing out lets go of the keys and the session, and of nothing of another device's", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const auth = authIn(stored());
  const seen = kept.get(HUB_KEY);
  asked.length = 0;
  assert.equal(await forgetDevice(null, undefined, seen), true);
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal(await A.readKeys(auth.id), null);
  assert.deepEqual(asked.map((a) => [a.url, a.bind]), [[`${HERE}/session/end`, auth.bind]]);
  // Another tab signed in as another device since: its keys stay.
  const other = await sealFresh({ ...PAIRED, device: "dev_01JD0000000000000000000017", hardens: true }, true, HERE);
  holdHub(other);
  assert.equal(await forgetDevice(null, undefined, seen), false);
  assert.ok(await A.readKeys(other.auth.id));
});

test("a browser that never says which databases it has keeps no key from going, nor any other tab waiting", async (t) => {
  await A.writeKeys({ id: "k1", device: DEVICE, bind: "b" });
  t.mock.timers.enable({ apis: ["setTimeout"] });
  indexedDB.databases = () => new Promise(() => {});
  try {
    const gone = A.dropKeysWhere((r) => r.device === DEVICE);
    t.mock.timers.tick(5_000);
    t.mock.timers.reset();
    await gone;
  } finally {
    delete indexedDB.databases;
  }
  assert.equal(typeof indexedDB.databases, "function");
  assert.deepEqual(await records(), []);
});

test("signing in again waits for the keys to go before the page does, though nothing says which device it is", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const auth = authIn(stored());
  let left = null;
  await signInAgain(() => (left = A.readKeys(auth.id)));
  assert.equal(await left, null, "gone by the time it is loaded again");
  assert.equal(kept.has(HUB_KEY), false);
});

test("signing out lets go of every key of its device, though another tab forgot the config, and of no other's", async () => {
  assert.ok(!SIGN_OUT_DATABASES.includes(A.AUTH_DATABASE), "another tab's pairing may be in it");
  hubSessions();
  await A.writeKeys({ id: "left-by-another-tab", device: DEVICE });
  await A.writeKeys({ id: "one-being-paired", device: "dev_01JD0000000000000000000018" });
  keepHub(JSON.stringify(PAIRED));
  await signOutHere({ revoke: null, device: null, reload: () => {} });
  assert.deepEqual([await A.readKeys("left-by-another-tab"), !!(await A.readKeys("one-being-paired"))], [null, true]);
  const other = await sealFresh({ ...PAIRED, hardens: true }, true, HERE);
  keepHub(JSON.stringify({ ...PAIRED, token: "an-older-one", device: "dev_01JD0000000000000000000017" }));
  kept.set(HUB_KEY, JSON.stringify({ ...other, token: "" }));
  await signOutHere({ revoke: null, device: null, reload: () => {} });
  assert.ok(await A.readKeys(other.auth.id));
});

test("a pairing another tab makes while this one still signs out keeps its keys, and signs in by them", async () => {
  hubSessions();
  for (const [why, written] of [["its config written", true], ["its config not written yet", false]]) {
    resetHubForTest();
    kept.set(HUB_KEY, JSON.stringify(PAIRED));
    await harden(tab().with);
    const left = authIn(stored());
    keepHub(kept.get(HUB_KEY));
    let stop;
    const stopped = new Promise((r) => (stop = r));
    let copied;
    const asks = new Promise((r) => (copied = r));
    let another = null;
    const out = signOutHere({ revoke: null, device: null, ms: 2_000, copy: () => (copied(), { name: "copy-1", stopped }), reload: (a) => (another = a) });
    // Its own config and keys are gone, and it waits for its engine: another tab pairs, through the relay.
    await asks;
    assert.equal(kept.has(HUB_KEY), false);
    const other = await sealFresh({ ...RELAYED, token: "the-newer-token", device: "dev_01JD0000000000000000000017", hardens: true }, true, "https://app.pill.link");
    if (written) kept.set(HUB_KEY, JSON.stringify({ ...other, token: "" }));
    stop();
    await out;
    assert.equal(another, written, why);
    assert.equal(await A.readKeys(left.id), null, why);
    const line = { readyState: 1 };
    await new S.Credentials(other.auth).authorise(line, null);
    assert.deepEqual(S.authOf(line), { by: "token", token: "the-newer-token" }, why);
  }
});

test("a tab that began on the plain token signs out the device another tab moved off it since", async () => {
  hubSessions();
  const { device: _device, ...nameless } = PAIRED;
  for (const [why, config, said, forgets] of [
    ["its config names the device", PAIRED, null, true],
    ["only its hub's welcome did", nameless, DEVICE, true],
    ["another device was welcomed here", nameless, "dev_01JD0000000000000000000017", false],
    ["nothing says which it is", nameless, null, false],
  ]) {
    resetHubForTest();
    kept.set(HUB_KEY, JSON.stringify(config));
    const seen = JSON.stringify(config);
    await harden(tab().with);
    const auth = authIn(stored());
    keepHub(seen);
    noteDevice(said);
    assert.equal(await forgetDevice(null), forgets, why);
    assert.equal(kept.has(HUB_KEY), !forgets, why);
    assert.equal(!!(await A.readKeys(auth.id)), !forgets, why);
  }
  // A device paired since, never this one's.
  resetHubForTest();
  kept.set(HUB_KEY, JSON.stringify({ ...PAIRED, token: "another", device: "dev_01JD0000000000000000000017" }));
  noteDevice(DEVICE);
  assert.equal(forgetHub(undefined, JSON.stringify(PAIRED)), false);
});

test("a page that starts lets go of old keys no config names, and of nothing it cannot read the config for", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await harden(tab().with);
  const { id } = authIn(stored());
  const later = Date.now() + 2 * 3_600_000;
  const held = async () => (await records()).map((r) => r.id);
  await A.writeKeys({ id: "stray" });
  await sweepKeys();
  assert.ok((await held()).includes("stray"), "just written: another tab may be pairing");
  const words = kept.get(HUB_KEY);
  for (const unread of ["{", JSON.stringify({ ...stored(), auth: { v: 2 } })]) {
    kept.set(HUB_KEY, unread);
    await sweepKeys(undefined, later);
    assert.ok((await held()).includes("stray") && (await held()).includes(id));
  }
  kept.set(HUB_KEY, words);
  await sweepKeys(undefined, later);
  assert.deepEqual(await held(), [id]);
  kept.delete(HUB_KEY);
  await sweepKeys(undefined, later);
  assert.deepEqual(await held(), [], "signed out: none is kept for");
});

test("a config that says nothing readable of its ways in is one with no token, never a device", () => {
  for (const auth of [null, 1, {}, { v: 2, id: "x", bind: "ab".repeat(32), device: DEVICE }, { v: 1, id: "x", bind: "zz", device: DEVICE }]) {
    assert.equal(authIn({ auth }), null);
    assert.equal(migrate(unsealed({ url: PAIRED.url, auth })), null);
  }
});

test("only a browser's own page gives its token up", () => {
  assert.equal(keepsInBrowser(false, {}), true);
  assert.equal(keepsInBrowser(true, {}), false, "the phone's shell: its vault");
  assert.equal(keepsInBrowser(false, { __pillTakeDeviceToken: () => null }), false, "the desktop app: the system's key store");
});

test("it waits for a line that has been up a while, and not at all for a hub that does not offer it", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  const t = tab();
  const up = { line: "open", device: DEVICE, features: ["feat:web_token_hardening"] };
  const saw = watchHarden(t.with, 40);
  saw({ ...up, features: [] });
  await sleep(80);
  assert.equal(stored().token, TOKEN);
  // Dropped before its time: an update rolled back, say.
  saw(up);
  await sleep(10);
  saw({ ...up, line: "offline" });
  await sleep(80);
  assert.equal(stored().token, TOKEN);
  saw(up);
  for (let i = 0; i < 100 && stored().token; i++) await sleep(10);
  nothingPlain();
});

test("on a line dialled again a key that is due waits for the welcome, and is not put off by the wait", async () => {
  hubSessions();
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  const t = tab();
  assert.equal(await harden(t.with), true);
  // The key is lost, so another is due at once.
  t.lost = ["key"];
  const was = t.keys.length;
  const saw = watchHarden(t.with, 60_000);
  const up = { line: "open", device: DEVICE, features: ["feat:web_token_hardening"] };
  saw({ ...up, sync: { phase: "reconnecting" } });
  await sleep(60);
  assert.equal(t.keys.length, was, "not before the hub said which it is");
  // Another hub answered: said with the line still open, just before it stops. Each of the two says so alone.
  saw({ ...up, sync: { phase: "offline" } });
  await sleep(60);
  assert.equal(t.keys.length, was, "not as the line is about to stop");
  saw({ ...up, hubKeyChanged: { key: "hub_key", pinned: "a", said: "b", routeId: null, primary: true } });
  await sleep(60);
  assert.equal(t.keys.length, was, "nor to another hub");
  saw({ ...up, sync: { phase: "core" } });
  for (let i = 0; i < 100 && t.keys.length === was; i++) await sleep(10);
  assert.equal(t.keys.length, was + 1, "at once when it has");
  for (let i = 0; i < 100 && t.lost.length; i++) await sleep(10);
  saw({ ...up, line: "offline" });
});
