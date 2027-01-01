// The one offer to turn on notifications in the running app, on a stand-in for the iOS or Android app's plugin
// (`window.Capacitor`): up by itself once the app has synced, once ever; Turn on has the system ask and registers the
// device for pushes at once, as Settings' Allow does; nothing where pushes cannot arrive or the system was asked before.
//
//   CHROME=… node --test test/mobile-push-prompt-browser.test.mjs      (needs dist/ and the release pill-hub)

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
/** The app's plugin, as the page meets it. `state`: the system's permission; `answer`: what it says once asked (null: never). */
const SHELL = ({ kind = "ios", state = "prompt", answer = "granted", updates = true } = {}) => `(() => {
  const KEY = "push-test-vault";
  const vault = () => JSON.parse(localStorage.getItem(KEY) ?? "{}");
  const keep = (v) => localStorage.setItem(KEY, JSON.stringify(v));
  const ota = { enabled: ${updates}, channel: "redpill", nativeVersion: "1.0.2", bundledVersion: "1.0.2", activeVersion: "1.0.2", usingOta: false, checking: false, staged: null, lastCheckedAt: 1, lastError: null, rolledBackFrom: null };
  const w = (window.__push = { state: ${J(state)}, answer: ${J(answer)}, calls: [], reply: null });
  const own = {
    addListener: () => Promise.resolve({ remove() {} }),
    vaultGet: async ({ key }) => ({ value: vault()[key] ?? null }),
    vaultSet: async ({ key, value }) => (keep({ ...vault(), [key]: value }), {}),
    vaultDelete: async ({ key }) => { const v = vault(); delete v[key]; keep(v); return {}; },
    otaGetState: async () => ota,
    otaConfirmBoot: async () => ({ confirmed: true }),
    pushPermission: async ({ request }) => {
      if (!request || w.state !== "prompt") return { state: w.state };
      w.calls.push(["ask", localStorage.getItem("pill.mobilePushPrompted")]);
      if (w.answer === null) await new Promise((r) => (w.reply = r));
      return { state: (w.state = w.answer ?? "granted") };
    },
    pushRegister: async (a) => { w.calls.push(["register", a.hubId, a.deviceId]); return {}; },
  };
  const plugin = new Proxy(own, { get: (t, k) => t[k] ?? (k === "then" ? undefined : async () => { throw Object.assign(new Error("not implemented"), { code: "UNIMPLEMENTED" }); }) });
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => ${J(kind)}, registerPlugin: () => plugin };
})();`;
const UP = `!!document.querySelector('.u-sheet.mpp .mpp-go')`;
const press = (sel) => `(document.querySelector(${J(sel)}).click(), true)`;
const KEPT = `localStorage.getItem('pill.mobilePushPrompted')`;
const calls = (name) => `window.__push.calls.filter(([n]) => n === ${J(name)})`;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** Long enough for an offer that would come: the first sync held steady, then two tries. */
const NEVER_MS = 3_000;

let app;
const stop = new AbortController();
let script = null;
/** A hub's id as a pill.link pairing keeps it: what a device registers for pushes with. */
const HUB_ID = "abcdefghijklmnopqrstuvwxyz234567";
/** The app up in a page loaded anew. */
const LOADED = `!!window.__push && typeof __pill !== 'undefined' && __pill.whole !== false && !!document.querySelector('.col, .main')`;
/** The member's notifications, on or off on every device, as Settings sets them. */
const allow = (on) => app.run(`__pill.the().send("member.set_notification_prefs", { enabled: ${on} }).answer.then((a) => a.ok || Promise.reject(new Error(JSON.stringify(a))))`);
/** The page loaded again as the app's on `over`; `kept`: what the device kept from before; `direct`: paired by the hub's own address; `at`: where it opens. */
async function open(over, { kept = null, direct = false, at = "#/" } = {}) {
  if (script) await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: script });
  await app.run(`(${kept === null ? `localStorage.removeItem('pill.mobilePushPrompted')` : `localStorage.setItem('pill.mobilePushPrompted', ${J(kept)})`}, location.hash = ${J(at)}, true)`);
  ({ identifier: script } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: SHELL(over) }));
  await app.run(`((c) => (${direct} ? delete c.hubId : (c.hubId = ${J(HUB_ID)}), localStorage.setItem('pill.hub', JSON.stringify(c)), true))(JSON.parse(localStorage.getItem('pill.hub')))`);
  await app.send("Page.reload");
  await app.until(LOADED, 30_000);
}

before(async () => {
  app = await openApp({ width: 390, height: 844, quiet: true, signal: stop.signal });
});
after(async () => {
  stop.abort();
  await app?.close();
});

test("in a browser: never by itself", async () => {
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false);
});

test("up by itself once synced, the focus on Not now; put away, it is noted and never comes again", async () => {
  await open({});
  await app.until(UP, 10_000);
  assert.equal(await app.run(KEPT), null, "shown is not answered");
  const words = await app.run(`document.querySelector('.u-sheet.mpp').innerText`);
  assert.deepEqual(words.split("\n").map((l) => l.trim()).filter(Boolean).sort(), ["Approvals, assistant replies, and finished work.", "Not now", "Turn on", "Turn on notifications"]);
  await app.until(`document.activeElement?.classList.contains('mpp-no')`, 3_000);
  assert.equal(await app.run(`document.getElementById(document.querySelector('.u-sheet.mpp').getAttribute('aria-describedby'))?.innerText`), "Approvals, assistant replies, and finished work.");
  await app.run(press(".mpp-no"));
  await app.until(`!(${UP})`, 5_000);
  assert.equal(await app.run(KEPT), "1");
  assert.deepEqual(await app.run(`window.__push.calls`), [], "the system was not asked");
  await app.send("Page.reload");
  await app.until(LOADED, 30_000);
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false, "not at the next start");
});

test("Turn on: noted, then the system asks once with the sheet held; granted, it goes and the device registers at once", async () => {
  await open({ answer: null });
  await app.until(UP, 10_000);
  await app.run(press(".mpp-go"));
  await app.until(`!!window.__push.reply`, 5_000);
  assert.deepEqual(await app.run(calls("ask")), [["ask", "1"]], "noted before the system asked");
  assert.deepEqual(await app.run(`['.mpp-no', '.mpp-go'].map((s) => document.querySelector(s).getAttribute('aria-disabled'))`), ["true", "true"]);
  await app.run(press(".mpp-go"));
  await app.run(press(".mpp-no"));
  await app.run(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
  await wait(400);
  assert.equal(await app.run(UP), true, "it stays while the system asks");
  assert.equal((await app.run(calls("ask"))).length, 1);
  assert.equal((await app.run(calls("register"))).length, 0);
  await app.run(`(window.__push.reply(), true)`);
  await app.until(`!(${UP})`, 5_000);
  await app.until(`${calls("register")}.length > 0`, 3_000);
  assert.equal((await app.run(calls("register")))[0][1], HUB_ID);
});

test("refused: it goes, and nothing registers", async () => {
  await open({ answer: "denied" });
  await app.until(UP, 10_000);
  await app.run(press(".mpp-go"));
  await app.until(`!(${UP})`, 5_000);
  await wait(500);
  assert.equal((await app.run(calls("register"))).length, 0);
});

test("a press beside it as it comes up is not an answer; a moment later it is", async () => {
  await open({});
  await app.until(UP, 10_000);
  const beside = async () => {
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: 195, y: 120, button: "left", clickCount: 1 });
  };
  await beside();
  await wait(500);
  assert.equal(await app.run(UP), true);
  assert.equal(await app.run(KEPT), null);
  await wait(3_000);
  await beside();
  await app.until(`!(${UP})`, 5_000);
  assert.equal(await app.run(KEPT), "1");
});

test("Escape is Not now", async () => {
  await open({});
  await app.until(UP, 10_000);
  await app.run(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true)`);
  await app.until(`!(${UP})`, 5_000);
  assert.equal(await app.run(KEPT), "1");
});

test("Android: offered where the app takes updates, never in the build without Google's push service", async () => {
  await open({ kind: "android", updates: false });
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false);
  await open({ kind: "android" });
  await app.until(UP, 10_000);
});

test("asked before, whatever was said: never offered", async () => {
  for (const state of ["granted", "denied"]) {
    await open({ state });
    await wait(NEVER_MS);
    assert.equal(await app.run(UP), false, state);
  }
});

test("paired by the hub's own address: offered once the workspace's row says the hub's id, and registered with it", async () => {
  await open({}, { direct: true });
  await app.until(UP, 10_000);
  const hub = await app.run(`__pill.the().row("workspace", "workspace").connection.relay.hub_id`);
  assert.match(hub, /^[a-z2-7]{32}$/);
  assert.notEqual(hub, HUB_ID, "the row's own, never the stand-in's");
  await app.run(press(".mpp-go"));
  await app.until(`!(${UP})`, 5_000);
  await app.until(`${calls("register")}.length > 0`, 3_000);
  assert.equal((await app.run(calls("register")))[0][1], hub);
});

test("no hub id known: never offered, and nothing noted; offered once it is", async () => {
  // Held on Settings' own page of it while the copy's workspace row is made one that says no id.
  await open({}, { direct: true, at: "#/settings/notifications" });
  await app.run(`(() => { const p = __pill.the(), row = p.row; window.__none = true; p.row = function (kind, key) { const r = row.call(this, kind, key); return kind === "workspace" && window.__none && r ? { ...r, connection: { ...r.connection, relay: { ...r.connection.relay, hub_id: null } } } : r; }; return true; })()`);
  // The member's row changed, so what the offer waits for is read again.
  const again = async () => (await allow(false), await allow(true));
  try {
    await again();
    await app.run(`(location.hash = '#/', true)`);
    await wait(NEVER_MS);
    assert.equal(await app.run(UP), false);
    assert.equal(await app.run(KEPT), null, "still to be offered once it can register");
    await app.run(`(window.__none = false, true)`);
    await again();
    await app.until(UP, 10_000);
  } finally {
    await allow(true);
  }
});

test("the workspace's row come last, after everything else: its coming alone brings the offer up", async () => {
  // Held on Settings' own page of it while the copy is made one the row has not come to: null, as the worker says it.
  await open({}, { direct: true, at: "#/settings/notifications" });
  await app.until(`!!__pill.the().row("workspace", "workspace")?.connection?.relay?.hub_id`, 10_000);
  await app.run(`(() => {
    const p = __pill.the(), w = p.watched.get("r:workspace:workspace"), row = w.value;
    const say = (value) => { w.value = value; for (const fn of [...w.listeners]) fn(value, false); };
    p.bySub.delete(w.sub);
    window.__come = () => say(row);
    say(null);
    return true;
  })()`);
  await app.run(`(location.hash = '#/', true)`);
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false);
  assert.equal(await app.run(KEPT), null);
  // The line's status, new on every round trip, has the offer looked at again too: said no more, only the row is left to.
  await app.run(`(__pill.the().statusListeners.clear(), window.__come(), true)`);
  await app.until(UP, 10_000);
});

test("notifications off: not offered, and nothing noted; turned on, it comes up", async () => {
  try {
    await allow(false);
    await open({});
    await wait(NEVER_MS);
    assert.equal(await app.run(UP), false);
    assert.equal(await app.run(KEPT), null);
    await allow(true);
    await app.until(UP, 10_000);
    // Off again under it, elsewhere: gone, with no answer given.
    await allow(false);
    await app.until(`!(${UP})`, 5_000);
    assert.equal(await app.run(KEPT), null);
  } finally {
    await allow(true);
  }
});

test("the first sync's screen, and the setup guide, take it down with no answer given; after either it is back", async () => {
  await open({});
  await app.until(UP, 10_000);
  await app.run(`__pill.showSync({ phase: "first", initial: true }).then(() => true)`);
  await app.until(`!(${UP})`, 5_000);
  await app.run(`__pill.showSync(null).then(() => true)`);
  await app.until(UP, 10_000);
  await app.run(`(__pill.onboarding.open(), true)`);
  await app.until(`location.hash.includes('onboarding') && !(${UP})`, 5_000);
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false, "never over the guide");
  await app.run(`(location.hash = '#/', true)`);
  await app.until(UP, 10_000);
  assert.equal(await app.run(KEPT), null);
});

test("gone elsewhere with it up: as it comes up, nothing; later it goes with no answer noted, and is back at the next start", async () => {
  await open({});
  await app.until(UP, 10_000);
  await app.run(`(location.hash = '#/settings/devices', true)`);
  await wait(500);
  assert.equal(await app.run(UP), true, "the app finding its first screen");
  await wait(3_000);
  await app.run(`(location.hash = '#/', true)`);
  await app.until(`!(${UP})`, 5_000);
  assert.equal(await app.run(KEPT), null, "gone elsewhere is no answer");
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false, "not again on this page");
  await app.send("Page.reload");
  await app.until(LOADED, 30_000);
  await app.until(UP, 10_000);
});

test("pulled down is Not now", async () => {
  await open({});
  await app.until(UP, 10_000);
  await wait(500);
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  try {
    const { x, y } = await app.run(`(() => { const r = document.querySelector('.u-sheet.mpp .u-grab').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 2 }; })()`);
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    for (let i = 1; i <= 12; i++) {
      await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + i * 15 }] });
      await wait(16);
    }
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await app.until(`!(${UP})`, 5_000);
    assert.equal(await app.run(KEPT), "1");
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
  }
});

test("on Settings' own page of it: never over it; left, it comes up", async () => {
  await open({}, { at: "#/settings/notifications" });
  await app.until(`!!document.querySelector('.nt-allow')`, 15_000);
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false);
  await app.run(`(location.hash = '#/', true)`);
  await app.until(UP, 10_000);
});

test("Allow pressed in Settings: the offer never comes up under the system's own ask, nor after the grant", async () => {
  await open({ answer: null }, { at: "#/settings/notifications" });
  await app.until(`!!document.querySelector('.nt-allow')`, 15_000);
  await app.run(press(".nt-allow"));
  await app.until(`!!window.__push.reply`, 5_000);
  await app.run(`(location.hash = '#/', true)`);
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false, "the system is asking");
  await app.run(`(window.__push.reply(), true)`);
  await app.until(`${calls("register")}.length > 0`, 3_000);
  await wait(NEVER_MS);
  assert.equal(await app.run(UP), false, "granted");
  assert.equal((await app.run(calls("ask"))).length, 1);
});

test("allowed in the sheet, Settings' page under it says so", async () => {
  await open({}, { at: "#/settings/notifications" });
  await app.until(`!!document.querySelector('.nt-allow')`, 15_000);
  await app.run(`(__pill.showMobilePushPrompt(true), true)`);
  await app.until(UP, 5_000);
  await app.run(press(".mpp-go"));
  await app.until(`!(${UP})`, 5_000);
  await app.until(`!document.querySelector('.nt-allow')`, 3_000);
});

test("Settings' Allow registers the device at once too", async () => {
  await open({}, { kept: "1" });
  await app.run(`(location.hash = '#/settings/notifications', true)`);
  await app.until(`!!document.querySelector('.nt-allow')`, 15_000);
  assert.equal((await app.run(calls("register"))).length, 0);
  await app.run(press(".nt-allow"));
  await app.until(`${calls("register")}.length > 0`, 3_000);
  assert.equal((await app.run(calls("register")))[0][1], HUB_ID);
});
