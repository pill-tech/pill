// Wave M-Store-2 (A13, B4): a paired phone keeps its device token in the vault (Keychain / Keystore, never in a
// backup), not in `localStorage["pill.hub"]`; an install paired before it moves there on its next start; and signing
// this device out lets go of its push registration and the vault's token as well as `pill.hub`. With no page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

const L = await load("shell/link");
const { HUB_KEY, HUB_TOKEN, WIPE_KEY, heldHub, holdHub, keepHub, sealHub, openHub, forgetHub, forgetDevice, signInAgain, signOutHere, releaseDevice, unsealed, sealedHubToken, dropCopy, wipePending, wipeUnopened, resetHubForTest, SIGN_OUT_DATABASES, offersSignOutHere } = L;

/** A storage over a Map, as `localStorage` answers. */
const storeOf = (kept) => ({ getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) });

/** A device's bridge: a vault over a Map, push, each call noted; `connectOnly` as a phone's unless said. */
function deviceOf({ connectOnly = true, vault = new Map(), refuse = false, liar = false, hang = false } = {}) {
  const calls = [];
  const never = new Promise(() => {});
  return {
    calls,
    vault,
    connectOnly,
    device: {
      connectOnly,
      vault: {
        get: async (k) => (calls.push(["get", k]), hang ? never : liar ? "something else" : (vault.get(k) ?? null)),
        set: async (k, v) => (calls.push(["set", k]), refuse ? false : (vault.set(k, v), true)),
        delete: async (k) => (calls.push(["delete", k]), hang ? never : (vault.delete(k), true)),
      },
      push: { unregister: async () => (calls.push(["unregister"]), hang ? never : true) },
    },
  };
}

const PAIRED = { url: "wss://hub.example/", token: "tok-1", device: "dev_1", mode: "relay", relayUrl: "https://pill.link", hubId: "hub_1", hubKey: "k" };

test("the vault key is a plain vault key, never one only native code writes", () => {
  assert.equal(HUB_TOKEN, "hub.token");
  assert.match(HUB_TOKEN, /^[a-z0-9._-]{1,64}$/);
  assert.doesNotMatch(HUB_TOKEN, /^(push|qa|share)\./);
});

test("a phone paired before the vault: its token moves there on start, and pill.hub keeps the rest", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const d = deviceOf();
  const raw = await openHub(d.device, storeOf(kept));
  // `config()` reads the whole config, token and all.
  assert.deepEqual(JSON.parse(raw), PAIRED);
  // The vault holds the token; pill.hub never does again.
  assert.equal(d.vault.get(HUB_TOKEN), "tok-1");
  const stored = JSON.parse(kept.get(HUB_KEY));
  assert.equal("token" in stored, false);
  assert.deepEqual(stored, Object.fromEntries(Object.entries(PAIRED).filter(([k]) => k !== "token")));
  // The next start reads it back from the vault.
  const again = await openHub(d.device, storeOf(kept));
  assert.deepEqual(JSON.parse(again), PAIRED);
  // And Sign in again forgets what it now keeps (the sealed words are this screen's).
  assert.equal(forgetHub(storeOf(kept)), true);
  assert.equal(kept.has(HUB_KEY), false);
  keepHub(null);
});

test("a vault that refuses, or reads back other words, leaves the token where it was: no pairing is lost", async () => {
  for (const opts of [{ refuse: true }, { liar: true }]) {
    const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
    const d = deviceOf(opts);
    const raw = await openHub(d.device, storeOf(kept));
    assert.deepEqual(JSON.parse(raw), PAIRED, JSON.stringify(opts));
    assert.equal(JSON.parse(kept.get(HUB_KEY)).token, "tok-1", "still kept in pill.hub");
  }
  keepHub(null);
});

test("a phone whose vault lost its token (a backup restored elsewhere) reads as not paired", async () => {
  const { token: _t, ...rest } = PAIRED;
  const kept = new Map([[HUB_KEY, JSON.stringify(rest)]]);
  const d = deviceOf();
  assert.equal(await openHub(d.device, storeOf(kept)), null);
  // Nothing written over: a sign-in replaces it.
  assert.deepEqual(JSON.parse(kept.get(HUB_KEY)), rest);
  // Nothing kept at all: nothing asked of the vault.
  const none = deviceOf();
  assert.equal(await openHub(none.device, storeOf(new Map())), null);
  assert.deepEqual(none.calls, []);
  keepHub(null);
});

test("the web keeps pill.hub as it is: nothing moves to a vault", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const d = deviceOf({ connectOnly: false });
  assert.deepEqual(JSON.parse(await openHub(d.device, storeOf(kept))), PAIRED);
  assert.equal(await sealHub(d.device, storeOf(kept)), kept.get(HUB_KEY));
  assert.equal(JSON.parse(kept.get(HUB_KEY)).token, "tok-1");
  assert.deepEqual(d.calls, []);
  assert.deepEqual(JSON.parse(await openHub(null, storeOf(kept))), PAIRED);
  keepHub(null);
});

/** `run` in the desktop app's window, whose shell hands `token` over once, as `pill/desktop/src/script.rs` does. */
async function inDeskWindow(token, run) {
  let given = token;
  globalThis.__pillTakeDeviceToken = () => {
    const now = given;
    given = null;
    return now;
  };
  globalThis.location = { origin: "http://127.0.0.1:7420" };
  try {
    return await run();
  } finally {
    delete globalThis.__pillTakeDeviceToken;
    delete globalThis.location;
    resetHubForTest();
  }
}
const DESK_URL = "ws://127.0.0.1:7420/";
const web = deviceOf({ connectOnly: false }).device;

test("the desktop: the token its shell hands over is used, and never written to pill.hub", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify({ url: DESK_URL })]]);
  const store = storeOf(kept);
  const everWritten = [];
  store.setItem = (k, v) => (everWritten.push(v), kept.set(k, v));
  await inDeskWindow("tok-desk", async () => {
    assert.deepEqual(JSON.parse(await openHub(web, store)), { url: DESK_URL, token: "tok-desk" });
    // What `main.tsx` and `sync.ts` write after: the upgrade to version 2, and a change of the ways.
    const v2 = { v: 2, url: DESK_URL, token: "tok-desk", cacheName: DESK_URL, routes: [], pinned: null, keys: {} };
    holdHub(v2, store);
    holdHub({ ...v2, pinned: "relay" }, store);
    // Read back, it is this device's still.
    assert.equal(unsealed(JSON.parse(kept.get(HUB_KEY))).token, "tok-desk");
    // A pairing link opened in this window: its token is not written either.
    holdHub({ ...PAIRED, token: "tok-link" }, store);
    assert.equal(unsealed(JSON.parse(kept.get(HUB_KEY))).token, "tok-link");
  });
  assert.equal(everWritten.length, 3);
  for (const raw of everWritten) assert.doesNotMatch(raw, /token|tok-/);
});

test("the desktop after `reset-devices`: a relaunch signs in with the new token, whatever the page had kept", async () => {
  const ways = { v: 2, url: DESK_URL, cacheName: DESK_URL, routes: [{ id: "a" }], pinned: null, keys: {} };
  for (const [what, was, want] of [
    ["what an earlier Pill kept, its token dead now", { ...ways, token: "tok-dead", device: "dev_dead" }, ways],
    ["what this one keeps", ways, ways],
    // Its token is for the hub that serves the page, never sent to another one.
    ["another hub's, from a pairing link", { ...ways, url: "wss://elsewhere.example/" }, { url: DESK_URL }],
    ["the same hub's, through a relay", { ...ways, mode: "relay", relayUrl: "https://pill.link" }, { url: DESK_URL }],
    ["nothing", null, { url: DESK_URL }],
  ]) {
    const kept = new Map(was ? [[HUB_KEY, JSON.stringify(was)]] : []);
    await inDeskWindow("tok-new", async () => {
      assert.deepEqual(JSON.parse(await openHub(web, storeOf(kept))), { ...want, token: "tok-new" }, what);
      assert.equal(sealedHubToken(), "tok-new", what);
    });
  }
});

test("the desktop with no token (a locked key store): the sign-in page, never a kept token", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify({ url: DESK_URL, token: "tok-dead" })]]);
  await inDeskWindow(null, async () => {
    assert.equal(await openHub(web, storeOf(kept)), null);
    assert.equal(sealedHubToken(), null);
  });
});

test("a sign-in on the phone: kept whole first, then sealed, and what Sign in again forgets follows it", async () => {
  const kept = new Map();
  const store = storeOf(kept);
  const d = deviceOf();
  holdHub(PAIRED, store);
  const sealed = await sealHub(d.device, store);
  assert.equal(sealed, kept.get(HUB_KEY));
  assert.equal(JSON.parse(sealed).token, undefined);
  assert.equal(d.vault.get(HUB_TOKEN), "tok-1");
  assert.equal(forgetHub(store), true);
  // Another tab's pill.hub written while the vault was asked: left as it is.
  const raced = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const rstore = storeOf(raced);
  heldHub(rstore);
  const slow = deviceOf();
  const set = slow.device.vault.set;
  slow.device.vault.set = async (k, v) => {
    raced.set(HUB_KEY, JSON.stringify({ ...PAIRED, token: "tok-2" }));
    return set(k, v);
  };
  await sealHub(slow.device, rstore);
  assert.equal(JSON.parse(raced.get(HUB_KEY)).token, "tok-2");
  keepHub(null);
});

test("forgetting this device lets go of its push registration and the vault's token; another device's pill.hub keeps them", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const d = deviceOf();
  await openHub(d.device, storeOf(kept));
  assert.equal(await forgetDevice(d.device, storeOf(kept)), true);
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal(d.vault.has(HUB_TOKEN), false);
  assert.ok(d.calls.some(([c]) => c === "unregister"));

  // Another tab paired since: its pill.hub, push and vault left alone.
  keepHub(JSON.stringify({ url: "wss://hub/", token: "old" }));
  const other = new Map([[HUB_KEY, JSON.stringify({ url: "wss://hub/", token: "new" })]]);
  const o = deviceOf({ vault: new Map([[HUB_TOKEN, "new"]]) });
  assert.equal(await forgetDevice(o.device, storeOf(other)), false);
  assert.equal(o.vault.get(HUB_TOKEN), "new");
  assert.deepEqual(o.calls, []);
  keepHub(null);
});

test("a native call that hangs or throws never holds signing out", async () => {
  const hung = deviceOf({ hang: true });
  const t0 = Date.now();
  await releaseDevice(hung.device, 50);
  assert.ok(Date.now() - t0 < 1_000);
  const thrower = { connectOnly: true, vault: { get: async () => null, set: async () => true, delete: () => { throw new Error("x"); } }, push: { unregister: async () => { throw new Error("y"); } } };
  await releaseDevice(thrower, 50);
});

test("Sign in again with the device's bridge: its keys let go of, then the page loads again", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const d = deviceOf();
  await openHub(d.device, storeOf(kept));
  let reloads = 0;
  await signInAgain(() => reloads++, storeOf(kept), d.device);
  assert.equal(reloads, 1);
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal(d.vault.has(HUB_TOKEN), false);
  // With no bridge, as before: at once.
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  heldHub(storeOf(kept));
  signInAgain(() => reloads++, storeOf(kept));
  assert.equal(reloads, 2);
  keepHub(null);
});

test("Disconnect & sign out: the hub asked to revoke first, then everything here forgotten, then the sign-in page", async () => {
  const order = [];
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const d = deviceOf();
  await openHub(d.device, storeOf(kept));
  await signOutHere({ revoke: async () => order.push("revoke"), device: d.device, store: storeOf(kept), reload: () => order.push(`reload:${kept.has(HUB_KEY)}:${d.vault.has(HUB_TOKEN)}`) });
  assert.deepEqual(order, ["revoke", "reload:false:false"]);
  assert.ok(d.calls.some(([c]) => c === "unregister"));

  // A revoke refused, thrown, or never answered still signs this device out.
  for (const revoke of [async () => ({ ok: false }), () => { throw new Error("offline"); }, async () => Promise.reject(new Error("lost")), () => new Promise(() => {}), null]) {
    const k = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
    heldHub(storeOf(k));
    let reloaded = 0;
    await signOutHere({ revoke, device: deviceOf().device, store: storeOf(k), reload: () => reloaded++, ms: 50 });
    assert.equal(reloaded, 1);
    assert.equal(k.has(HUB_KEY), false);
  }
  keepHub(null);
});

test("once the vault holds the token, every write of pill.hub leaves it out and every read puts it back in memory", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const store = storeOf(kept);
  const d = deviceOf();
  await openHub(d.device, store);
  assert.equal(sealedHubToken(), "tok-1");
  // Wave M2's writers: the upgrade to version 2 and a key a welcome says, each with the token in hand.
  const v2 = { ...PAIRED, v: 2, cacheName: PAIRED.url, routes: [], pinned: null, keys: { hub: "hpk_00000000000000000000" } };
  holdHub(v2, store);
  const written = JSON.parse(kept.get(HUB_KEY));
  assert.equal("token" in written, false, "a write put the token back");
  assert.equal(written.v, 2);
  assert.equal(written.keys.hub, "hpk_00000000000000000000");
  // Read back with the vault's token (identity for `keptNow`, `upgraded`), never written.
  assert.equal(unsealed(written).token, "tok-1");
  assert.equal(unsealed({ ...written, token: "tok-2" }).token, "tok-2", "a token written is never replaced");
  assert.equal(unsealed(null), null);
  // Sign in again still forgets what was written since.
  assert.equal(forgetHub(store), true);
  assert.equal(sealedHubToken(), null, "nothing sealed once the hub is forgotten");
  // Nothing sealed: a new pairing is written whole until its own seal.
  holdHub(PAIRED, store);
  assert.equal(JSON.parse(kept.get(HUB_KEY)).token, "tok-1");
  keepHub(null);
});

test("a sealed config rewritten for the same device is still this screen's; another device's token is not", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const store = storeOf(kept);
  await openHub(deviceOf().device, store);
  // Rewritten (keys learned) without this screen's `keepHub`: the same device by the vault's token.
  kept.set(HUB_KEY, JSON.stringify({ ...JSON.parse(kept.get(HUB_KEY)), keys: { hub: "hpk_11111111111111111111" } }));
  assert.equal(forgetHub(store), true);
  // Another device's pairing written in plain (not sealed): left alone.
  kept.set(HUB_KEY, JSON.stringify(PAIRED));
  await openHub(deviceOf().device, store);
  kept.set(HUB_KEY, JSON.stringify({ ...PAIRED, token: "tok-9" }));
  assert.equal(forgetHub(store), false);
  keepHub(null);
});

/** An `indexedDB` whose deletes answer as `how` says, each noted. */
function idbOf(how = "success") {
  const deleted = [];
  return {
    deleted,
    idb: {
      deleteDatabase(name) {
        deleted.push(name);
        const r = { onsuccess: null, onerror: null, onblocked: null };
        // "late": blocked first, then deleted once the last connection closes (after a sign-out's cap).
        if (how === "late") setTimeout(() => r.onblocked?.(), 0), setTimeout(() => r.onsuccess?.(), 80);
        else if (how !== "hang") setTimeout(() => (how === "success" ? r.onsuccess?.() : how === "blocked" ? r.onblocked?.() : r.onerror?.()), 0);
        return r;
      },
    },
  };
}

test("Disconnect & sign out deletes this hub's copy and outbox, and its drafts; a copy it could not delete is deleted at the next start", async () => {
  // Deleted at once: no mark left.
  {
    const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
    heldHub(storeOf(kept));
    const { idb, deleted } = idbOf("success");
    const order = [];
    await signOutHere({ revoke: null, device: deviceOf().device, store: storeOf(kept), idb, copy: () => (order.push("stop"), "wss://hub.example/"), clearDrafts: () => order.push("drafts"), reload: () => order.push("reload") });
    assert.deepEqual(deleted, ["pill-sync:wss://hub.example/", ...SIGN_OUT_DATABASES]);
    assert.deepEqual(order, ["stop", "drafts", "reload"]);
    assert.equal(kept.has(WIPE_KEY), false);
  }
  // Blocked (its engine still had it open): marked, and the next start deletes it and takes the mark away.
  {
    const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
    heldHub(storeOf(kept));
    await signOutHere({ revoke: null, device: deviceOf().device, store: storeOf(kept), idb: idbOf("blocked").idb, copy: () => "wss://hub.example/", reload: () => {}, ms: 50 });
    assert.equal(kept.get(WIPE_KEY), "wss://hub.example/");
    const failing = idbOf("error");
    await wipePending(storeOf(kept), failing.idb);
    assert.equal(kept.get(WIPE_KEY), "wss://hub.example/", "a delete that failed keeps its mark for the next start");
    const next = idbOf("success");
    await wipePending(storeOf(kept), next.idb);
    assert.deepEqual(next.deleted, ["pill-sync:wss://hub.example/"]);
    assert.equal(kept.has(WIPE_KEY), false);
    // Nothing marked: nothing deleted.
    const none = idbOf("success");
    await wipePending(storeOf(kept), none.idb);
    assert.deepEqual(none.deleted, []);
  }
  // A delete that never answers, or no indexedDB at all, never holds the sign-out.
  assert.equal(await dropCopy("x", idbOf("hang").idb, 30), false);
  assert.equal(await dropCopy("x", null), false);
  assert.equal(await dropCopy("", null), true);
  keepHub(null);
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

test("a stale tab's sign-out leaves another device's pairing its copy, drafts and pictures; an empty pill.hub still wipes", async () => {
  // Tabs A and B on hub H; A signed out and paired again (another device token, the same copy name) since.
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(kept));
  kept.set(HUB_KEY, JSON.stringify({ ...PAIRED, token: "tok-2", device: "dev_2" }));
  const { idb, deleted } = idbOf("success");
  const order = [];
  await signOutHere({ revoke: null, device: null, store: storeOf(kept), idb, copy: () => (order.push("stop"), PAIRED.url), clearDrafts: () => order.push("drafts"), clearCaches: () => order.push("pictures"), clearFrecency: () => order.push("recent"), reload: (another) => order.push(another ? "reload: another's" : "reload") });
  assert.deepEqual(order, ["reload: another's"], "nothing of the newer pairing's is wiped");
  assert.deepEqual(deleted, []);
  assert.equal(JSON.parse(kept.get(HUB_KEY)).token, "tok-2");
  assert.equal(kept.has(WIPE_KEY), false);

  // Signed out elsewhere already (pill.hub empty): still wiped, pictures and View bundles too.
  const empty = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(empty));
  empty.delete(HUB_KEY);
  const e = idbOf("success");
  const done = [];
  await signOutHere({ revoke: null, device: null, store: storeOf(empty), idb: e.idb, copy: () => (done.push("stop"), PAIRED.url), clearDrafts: () => done.push("drafts"), clearCaches: () => done.push("pictures"), clearFrecency: () => done.push("recent"), reload: (another) => done.push(another ? "reload: another's" : "reload") });
  assert.deepEqual(done, ["stop", "drafts", "pictures", "recent", "reload"], "the palette's Recent wiped with the drafts and pictures");
  assert.deepEqual(e.deleted, [`pill-sync:${PAIRED.url}`, "pill-sidebar-pages"]);

  // Signed in elsewhere by another tab while this one's copy was being deleted: told as late as that.
  const late = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(late));
  let told = null;
  await signOutHere({ revoke: null, device: null, store: storeOf(late), idb: idbOf("success").idb, copy: () => PAIRED.url, clearDrafts: () => late.set(HUB_KEY, JSON.stringify({ ...PAIRED, token: "tok-3" })), reload: (another) => (told = another) });
  assert.equal(told, true);
  keepHub(null);
});

test("an explicit sign-out offline clears the pictures and the View bundles too", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(kept));
  const { idb, deleted } = idbOf("success");
  let pictures = 0;
  // The revoke never answers (offline): still signed out, everything cleared.
  await signOutHere({ revoke: () => new Promise(() => {}), device: null, store: storeOf(kept), idb, copy: () => PAIRED.url, clearCaches: () => pictures++, reload: () => {}, ms: 30 });
  assert.equal(pictures, 1);
  assert.ok(deleted.includes("pill-sidebar-pages"), deleted.join());
  keepHub(null);
});

test("the copy is deleted only once its engine said it stopped (its disk closed), or past the cap", async () => {
  const order = [];
  const idb = { deleteDatabase: (n) => { order.push(`delete:${n}`); const r = {}; setTimeout(() => r.onsuccess?.(), 0); return r; } };
  {
    const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
    heldHub(storeOf(kept));
    const stopped = sleep(20).then(() => order.push("stopped"));
    await signOutHere({ revoke: null, device: null, store: storeOf(kept), idb, copy: () => ({ name: "H", stopped }), reload: () => order.push("reload") });
    assert.deepEqual(order.slice(0, 2), ["stopped", "delete:pill-sync:H"]);
    assert.equal(kept.has(WIPE_KEY), false);
  }
  // A worker that never answers holds the sign-out no longer than the cap.
  order.length = 0;
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(kept));
  const t0 = Date.now();
  await signOutHere({ revoke: null, device: null, store: storeOf(kept), idb, copy: () => ({ name: "H", stopped: new Promise(() => {}) }), reload: () => order.push("reload"), ms: 40 });
  assert.ok(Date.now() - t0 < 1_000);
  assert.ok(order.includes("delete:pill-sync:H"));
  keepHub(null);
});

test("a delete that finishes late takes its mark away while the page lives; other marks stay", async () => {
  // At sign-out: blocked past the cap, then deleted once the engine's connection closed.
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(kept));
  await signOutHere({ revoke: null, device: null, store: storeOf(kept), idb: idbOf("late").idb, copy: () => "H", reload: () => {}, ms: 30 });
  assert.equal(kept.get(WIPE_KEY), "H", "marked while not yet gone");
  await sleep(150);
  assert.equal(kept.has(WIPE_KEY), false, "the late success took the mark away");

  // At start (`wipePending`), past its cap: the late success takes the mark away too, a re-pair in this page reuses
  // nothing marked; a copy that failed keeps its own mark.
  const store = new Map([[WIPE_KEY, "A\nB"]]);
  const idb = {
    deleteDatabase(n) {
      const r = {};
      if (n === "pill-sync:A") setTimeout(() => r.onblocked?.(), 0), setTimeout(() => r.onsuccess?.(), 80);
      else setTimeout(() => r.onerror?.(), 0);
      return r;
    },
  };
  await wipePending(storeOf(store), idb, 30);
  assert.equal(store.get(WIPE_KEY), "A\nB");
  await sleep(150);
  assert.equal(store.get(WIPE_KEY), "B");
  keepHub(null);
});

test("a vault that gives no token marks nothing at start: a Keychain / Keystore that failed for a moment loses no copy", async () => {
  resetHubForTest();
  const { token: _t, ...rest } = PAIRED;
  const sealed = { ...rest, v: 2, cacheName: "wss://first.example/" };
  const kept = new Map([[HUB_KEY, JSON.stringify(sealed)]]);
  const vault = new Map();
  // Launch 1: the vault answers none (`native.ts` turns a rejection into null; Android's `VaultRead.Keep` too).
  assert.equal(await openHub(deviceOf({ vault }).device, storeOf(kept)), null);
  assert.equal(kept.has(WIPE_KEY), false, "nothing marked on a null read");
  // A slow vault: not paired this time, nothing marked either.
  const t0 = Date.now();
  assert.equal(await openHub(deviceOf({ vault, hang: true }).device, storeOf(kept)), null);
  assert.ok(Date.now() - t0 < 5_000);
  assert.equal(kept.has(WIPE_KEY), false);
  // Launch 2 (a new page: nothing in memory): the vault answers again. Nothing is deleted, and the pairing opens.
  resetHubForTest();
  vault.set(HUB_TOKEN, "tok-1");
  const { idb, deleted } = idbOf("success");
  await wipePending(storeOf(kept), idb);
  assert.deepEqual(deleted, []);
  assert.deepEqual(JSON.parse(await openHub(deviceOf({ vault }).device, storeOf(kept))), { ...sealed, token: "tok-1" });
  // Opened: a pairing after it on this screen gives nothing up.
  wipeUnopened(storeOf(kept));
  assert.equal(kept.has(WIPE_KEY), false, "pill-sync:wss://first.example/ kept");
  resetHubForTest();
});

test("a restored backup, then a pairing on this screen: the config it gives up has its copy marked and deleted before the line starts", async () => {
  resetHubForTest();
  const { token: _t, ...rest } = PAIRED;
  const sealed = { ...rest, v: 2, cacheName: "wss://first.example/" };
  const kept = new Map([[HUB_KEY, JSON.stringify(sealed)], [WIPE_KEY, "older"]]);
  const d = deviceOf();
  assert.equal(await openHub(d.device, storeOf(kept)), null);
  assert.equal(kept.get(WIPE_KEY), "older", "openHub marks nothing");
  // The member pairs again (`main.tsx`'s `signedIn`): the new config kept, the old one's copy marked, marks deleted,
  // then the token sealed and the line started.
  holdHub({ ...PAIRED, token: "tok-2" }, storeOf(kept));
  wipeUnopened(storeOf(kept));
  assert.equal(kept.get(WIPE_KEY), "older\nwss://first.example/");
  const { idb, deleted } = idbOf("success");
  await wipePending(storeOf(kept), idb);
  assert.deepEqual(deleted.sort(), ["pill-sync:older", "pill-sync:wss://first.example/"]);
  assert.equal(kept.has(WIPE_KEY), false);
  // Consumed: a second pairing in this page marks nothing again.
  wipeUnopened(storeOf(kept));
  assert.equal(kept.has(WIPE_KEY), false);
  // A config with no copy name, or none kept at all, marks nothing.
  resetHubForTest();
  await openHub(deviceOf().device, storeOf(new Map([[HUB_KEY, "{}"]])));
  wipeUnopened(storeOf(kept));
  assert.equal(kept.has(WIPE_KEY), false);
  resetHubForTest();
});

test("Sign in again marks this hub's copy once it is forgotten; a stale tab marks nothing", async () => {
  resetHubForTest();
  const cfg = { ...PAIRED, cacheName: "wss://mine.example/" };
  // With the device's bridge: forgotten, so marked, then the page loads again.
  const kept = new Map([[HUB_KEY, JSON.stringify(cfg)]]);
  const d = deviceOf();
  await openHub(d.device, storeOf(kept));
  let reloads = 0;
  await signInAgain(() => reloads++, storeOf(kept), d.device);
  assert.equal(kept.has(HUB_KEY), false);
  assert.equal(kept.get(WIPE_KEY), "wss://mine.example/");
  assert.equal(reloads, 1);
  // With no bridge (the web): the same, at once.
  const web = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  heldHub(storeOf(web));
  signInAgain(() => reloads++, storeOf(web));
  assert.equal(web.get(WIPE_KEY), PAIRED.url, "its line names the copy when it has no cacheName");
  assert.equal(reloads, 2);

  // A stale tab: another tab signed in since, for another device. Nothing forgotten, nothing marked, still reloaded.
  const fresh = JSON.stringify({ ...PAIRED, token: "tok-new", cacheName: "wss://newer.example/" });
  const shared = new Map([[HUB_KEY, fresh]]);
  keepHub(JSON.stringify(cfg));
  await signInAgain(() => reloads++, storeOf(shared), deviceOf().device);
  assert.equal(shared.get(HUB_KEY), fresh);
  assert.equal(shared.has(WIPE_KEY), false);
  keepHub(JSON.stringify(cfg));
  signInAgain(() => reloads++, storeOf(shared));
  assert.equal(shared.has(WIPE_KEY), false);
  assert.equal(reloads, 4);
  resetHubForTest();
});

test("openHub right after a seal takes the token it read back: the vault is not asked again", async () => {
  const kept = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  const d = deviceOf();
  assert.deepEqual(JSON.parse(await openHub(d.device, storeOf(kept))), PAIRED);
  assert.deepEqual(d.calls.filter(([c]) => c === "get").length, 1, "only the seal's read-back");
  // A transient vault failure right after the seal no longer reads as not paired.
  const flaky = deviceOf();
  let gets = 0;
  const get = flaky.device.vault.get;
  flaky.device.vault.get = async (k) => (++gets === 1 ? get(k) : Promise.reject(new Error("busy")));
  const k2 = new Map([[HUB_KEY, JSON.stringify(PAIRED)]]);
  assert.deepEqual(JSON.parse(await openHub(flaky.device, storeOf(k2))), PAIRED);
  assert.equal(k2.has(WIPE_KEY), false);
  keepHub(null);
});

test("the sign-out row is offered, and found by Settings' search, only where it is drawn: never in the desktop app", async () => {
  assert.equal(offersSignOutHere(false, "http://127.0.0.1:4317"), false, "the desktop app's window");
  assert.equal(offersSignOutHere(false, "https://hub.tail", { __TAURI_INTERNALS__: {} }), false);
  assert.equal(offersSignOutHere(false, "https://hub.tail"), true, "the web and the PWA");
  assert.equal(offersSignOutHere(true, "capacitor://localhost"), true, "the phone");
  const F = await load("settings/find");
  const names = (o) => F.generalFinds([], o).map((f) => f.name);
  assert.ok(names().includes("Disconnect & sign out this device"));
  assert.ok(names({ signOutHere: true }).includes("Disconnect & sign out this device"));
  assert.ok(!names({ signOutHere: false }).includes("Disconnect & sign out this device"));
});
