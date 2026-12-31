// The iOS / Android app's one offer to turn on notifications (`shell/mobilePushPromptLogic.ts`): only where the system was
// never asked and a push can arrive, only once the app is ready and the member free, and once ever, whatever the answer.
//
//   node --test src/shell/mobilePushPromptLogic.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { load, loadMany } from "../../test/ts.mjs";

const L = await load("shell/mobilePushPromptLogic");
const settle = () => new Promise((r) => setImmediate(r));

/** One launch of the app on a device (`kept`: what it kept from the launches before). `log`: what was done, in order. */
function launch({ kind = "ios", updates = true, state = "prompt", answer = () => "granted", kept = { prompted: false } } = {}) {
  const timers = new Map();
  let n = 0;
  const w = { log: [], prompt: L.NO_PUSH_PROMPT, held: false, state, answer, updates, kept, timers };
  w.p = L.makePushPrompter({
    kind: () => kind,
    takesUpdates: async () => (w.log.push("updates?"), w.updates),
    permission: async (request) => {
      w.log.push(request ? "ask" : "read");
      return request ? w.answer() : w.state;
    },
    prompted: () => kept.prompted,
    mark: () => (w.log.push("mark"), (kept.prompted = true)),
    held: () => w.held,
    changed: (p) => (w.prompt = p),
    later: (fn, ms) => {
      const id = ++n;
      timers.set(id, { fn, ms });
      return () => timers.delete(id);
    },
  });
  w.tick = async () => {
    for (const [id, t] of [...timers]) (assert.equal(t.ms, 1_000), timers.delete(id), t.fn());
    await settle();
  };
  w.ready = async (on = true) => (w.p.ready(on), await settle());
  return w;
}

test("ready, on a phone whose system was never asked: offered, with no timer left", async () => {
  for (const kind of ["ios", "android"]) {
    const w = launch({ kind });
    await settle();
    assert.equal(w.prompt.up, false, "never before the app is ready");
    assert.deepEqual(w.log, [], "nothing even read");
    await w.ready();
    assert.deepEqual(w.prompt, { up: true, asking: false });
    assert.equal(w.timers.size, 0);
    assert.equal(w.kept.prompted, false, "shown is not answered");
  }
});

test("never in a browser or the desktop app", async () => {
  for (const kind of ["web", "desktop"]) {
    const w = launch({ kind });
    await w.ready();
    assert.equal(w.prompt.up, false, kind);
    assert.deepEqual(w.log, [], kind);
  }
});

test("Android without Google's push service (it takes no updates): never, and the permission is not read; iOS is not asked that", async () => {
  const w = launch({ kind: "android", updates: false });
  await w.ready();
  assert.equal(w.prompt.up, false);
  assert.deepEqual(w.log, ["updates?"]);
  const ios = launch({ kind: "ios", updates: false });
  await ios.ready();
  assert.equal(ios.prompt.up, true);
  assert.deepEqual(ios.log, ["read"]);
});

test("granted or denied already: never offered, nothing noted", async () => {
  for (const state of ["granted", "denied"]) {
    const w = launch({ state });
    await w.ready();
    assert.equal(w.prompt.up, false, state);
    assert.equal(w.timers.size, 0, "nor looked at again");
    assert.equal(w.kept.prompted, false);
  }
});

test("a device that cannot say is not asked", async () => {
  const w = launch();
  const p = L.makePushPrompter({ kind: () => "ios", permission: () => Promise.reject(new Error("gone")), prompted: () => false, held: () => false, changed: (v) => (w.prompt = v), later: () => assert.fail("no retry") });
  p.ready(true);
  await settle();
  assert.equal(w.prompt.up, false);
});

test("held: tried again each second, the device not touched meanwhile, and offered once free", async () => {
  const w = launch();
  w.held = true;
  await w.ready();
  for (let i = 0; i < 3; i++) await w.tick();
  assert.equal(w.prompt.up, false);
  assert.deepEqual(w.log, []);
  w.held = false;
  await w.tick();
  assert.equal(w.prompt.up, true);
});

test("the member starts on something while the device answers: it waits; granted in Settings meanwhile: it never comes", async () => {
  const w = launch();
  w.p.ready(true);
  w.held = true;
  await settle();
  assert.equal(w.prompt.up, false);
  assert.equal(w.timers.size, 1);
  w.state = "granted";
  w.held = false;
  await w.tick();
  assert.equal(w.prompt.up, false);
  assert.equal(w.timers.size, 0);
});

test("no longer ready before or while it is up: gone, with no answer noted; ready again, offered again", async () => {
  const w = launch();
  w.p.ready(true);
  w.p.ready(false);
  await settle();
  assert.equal(w.prompt.up, false, "an answer the device gave late says nothing");
  await w.ready();
  assert.equal(w.prompt.up, true);
  await w.ready(false);
  assert.equal(w.prompt.up, false);
  assert.equal(w.kept.prompted, false);
  await w.ready();
  assert.equal(w.prompt.up, true);
});

test("Not now: noted at once, and never offered again, on this page or a later start", async () => {
  const w = launch();
  await w.ready();
  w.p.dismiss();
  assert.equal(w.prompt.up, false);
  assert.equal(w.kept.prompted, true);
  await w.ready(false);
  await w.ready();
  assert.equal(w.prompt.up, false);
  const next = launch({ kept: w.kept });
  await next.ready();
  assert.equal(next.prompt.up, false);
  assert.deepEqual(next.log, [], "the device is not even asked");
});

test("the member gone elsewhere with it up: no answer, so not again on this page, and offered at the next start", async () => {
  const w = launch();
  w.p.leave();
  await w.ready();
  assert.equal(w.prompt.up, true, "nothing to leave before it is up");
  w.p.leave();
  assert.equal(w.prompt.up, false);
  assert.equal(w.kept.prompted, false);
  await w.ready(false);
  await w.ready();
  assert.equal(w.prompt.up, false, "not again on this page");
  const next = launch({ kept: w.kept });
  await next.ready();
  assert.equal(next.prompt.up, true);
  // The system asking is an answer under way: going elsewhere takes nothing down.
  let answer;
  next.answer = () => new Promise((r) => (answer = r));
  const asked = next.p.turnOn();
  await settle();
  next.p.leave();
  assert.deepEqual(next.prompt, { up: true, asking: true });
  answer("granted");
  await asked;
  assert.equal(next.prompt.up, false);
});

test("the host's gates: each one alone keeps it down, and nothing after the first that does is read", () => {
  const line = { synced: true, gate: false, member: true, signedOut: false };
  assert.equal(L.connected(line), true);
  for (const off of [{ synced: false }, { gate: true }, { member: false }, { signedOut: true }]) assert.equal(L.connected({ ...line, ...off }), false, JSON.stringify(off));
  const open = { settled: true, guideDecided: true, onboarding: false, wanted: true, registers: true };
  const ask = (over = {}) => {
    const read = [];
    const at = { ...open, ...over };
    return { may: L.mayOffer(Object.fromEntries(Object.keys(at).map((k) => [k, () => (read.push(k), at[k])]))), read };
  };
  assert.equal(ask().may, true);
  // Notifications off (false), and the rows that say so not come yet (null).
  for (const [k, v] of [["settled", false], ["guideDecided", false], ["onboarding", true], ["wanted", false], ["wanted", null], ["registers", false]]) {
    const { may, read } = ask({ [k]: v });
    assert.equal(may, false, `${k}: ${v}`);
    assert.equal(read.at(-1), k);
  }
});

test("Turn on: noted before the system asks, once however often pressed, not put away while it asks, then gone", async () => {
  const w = launch();
  await w.ready();
  w.log.length = 0;
  let answer;
  w.answer = () => new Promise((r) => (answer = r));
  const first = w.p.turnOn();
  void w.p.turnOn();
  await settle();
  w.p.dismiss();
  assert.deepEqual(w.prompt, { up: true, asking: true });
  assert.deepEqual(w.log, ["mark", "ask"]);
  answer("granted");
  await first;
  assert.deepEqual(w.prompt, { up: false, asking: false });
  assert.deepEqual(w.log, ["mark", "ask"]);
});

test("the app closed while the system asks: the next start does not offer it again", async () => {
  const w = launch();
  await w.ready();
  w.answer = () => new Promise(() => {});
  void w.p.turnOn();
  const next = launch({ kept: w.kept });
  await next.ready();
  assert.equal(next.prompt.up, false);
});

test("refused, or the ask failed: gone, and never offered again", async () => {
  for (const answer of [() => "denied", () => "prompt", () => Promise.reject(new Error("gone"))]) {
    const w = launch({ answer });
    await w.ready();
    await w.p.turnOn();
    assert.deepEqual(w.prompt, { up: false, asking: false });
    await w.ready(false);
    await w.ready();
    assert.equal(w.prompt.up, false);
  }
});

test("by hand: up and down whatever the gates say, and stop ends every wait", async () => {
  const w = launch({ kind: "web" });
  w.p.put(true);
  assert.equal(w.prompt.up, true);
  w.p.put(false);
  assert.equal(w.prompt.up, false);
  assert.equal(w.kept.prompted, false);
  const held = launch();
  held.held = true;
  await held.ready();
  held.p.stop();
  assert.equal(held.timers.size, 0);
});

// ------------------------------------------------------------------ the page's own wiring (`mobilePushPrompt.ts`)

/** `mobilePushPrompt.ts` with the page, the app's plugin and the shell stood in for (`g`). */
async function wired() {
  const g = (globalThis.__pushTest = { calls: [], locked: false, dictating: "idle", held: null, staged: null, kept: new Map(), answer: "granted", state: "prompt", screen: { kind: "none" } });
  g.platform = {
    kind: "ios",
    otaGetState: async () => ({ enabled: true }),
    push: { permission: async (request) => (g.calls.push([request ? "ask" : "read", g.kept.get("pill.mobilePushPrompted") ?? null]), request ? g.answer : g.state) },
  };
  globalThis.localStorage = { getItem: (k) => g.kept.get(k) ?? null, setItem: (k, v) => void g.kept.set(k, v) };
  globalThis.document = { visibilityState: "visible" };
  const [P, S] = await loadMany(["shell/mobilePushPrompt", "shell/pushPermission"], {
    "../dictation/record": "const dictation = () => globalThis.__pushTest.dictating;",
    "../platform": "const getPlatform = () => globalThis.__pushTest.platform;",
    "../route": "const place = () => ({ project: null, screen: globalThis.__pushTest.screen });",
    "./appLockState": "const appLocked = () => globalThis.__pushTest.locked;",
    "./mobileOta": "const otaPrompt = () => ({ staged: globalThis.__pushTest.staged });",
    "./pushRegistration": "const refreshPushRegistration = () => globalThis.__pushTest.calls.push(['refresh']);",
    "./whatsNewState": "const whatsNewHeld = () => globalThis.__pushTest.held;",
  });
  return { g, P, S };
}

test("on the page: each thing that holds it does, and it comes up within a second of the last", async () => {
  const { g, P } = await wired();
  try {
    g.locked = true;
    P.pushPromptReady(true);
    const holds = [
      ["the App lock", () => (g.locked = false), () => (g.dictating = "recording")],
      ["dictation", () => (g.dictating = "idle"), () => (g.held = "typing")],
      ["typing", () => (g.held = null), () => (g.staged = { version: "1" })],
      ["the app's own update", () => (g.staged = null), () => (document.visibilityState = "hidden")],
      ["the app put away", () => (document.visibilityState = "visible"), () => (g.screen = { kind: "settings-page", area: "notifications", path: ["devices", "dev_1"] })],
      ["Settings' Notifications", () => (g.screen = { kind: "settings-page", area: "devices" }), () => {}],
    ];
    for (const [what, free, next] of holds) {
      await new Promise((r) => setTimeout(r, L.PUSH_PROMPT_RETRY_MS + 100));
      assert.equal(P.pushPrompt().up, false, what);
      next();
      free();
    }
    await new Promise((r) => setTimeout(r, L.PUSH_PROMPT_RETRY_MS + 100));
    assert.equal(P.pushPrompt().up, true);
  } finally {
    P.stopPushPrompt();
  }
});

test("on the page: Turn on keeps the note before the system asks, then registers this device", async () => {
  const { g, P } = await wired();
  P.pushPromptReady(true);
  await settle();
  assert.equal(P.pushPrompt().up, true);
  await P.turnOnPush();
  assert.deepEqual(g.calls, [["read", null], ["ask", "1"], ["refresh"]]);
  assert.equal(P.pushPrompt().up, false);
});

test("on the page: while Settings has the system ask, it waits; granted there, it never comes and the device registers once", async () => {
  const { g, P, S } = await wired();
  try {
    let answer;
    g.answer = new Promise((r) => (answer = r));
    const asked = S.askPushPermission();
    P.pushPromptReady(true);
    await new Promise((r) => setTimeout(r, L.PUSH_PROMPT_RETRY_MS + 100));
    assert.equal(P.pushPrompt().up, false);
    assert.deepEqual(g.calls, [["ask", null]], "the permission still reads as never asked: not even read");
    g.state = "granted";
    answer("granted");
    assert.equal(await asked, "granted");
    await new Promise((r) => setTimeout(r, L.PUSH_PROMPT_RETRY_MS + 100));
    assert.equal(P.pushPrompt().up, false);
    assert.deepEqual(g.calls, [["ask", null], ["refresh"], ["read", null]]);
  } finally {
    P.stopPushPrompt();
  }
});

test("on the page: Settings reads what the sheet's ask was answered, and a read under way across the ask changes nothing", async () => {
  const { g, P, S } = await wired();
  assert.equal(S.pushPermission(), null);
  await S.readPushPermission();
  assert.equal(S.pushPermission(), "prompt");
  P.showMobilePushPrompt(true);
  let late;
  const read = g.platform.push.permission;
  g.platform.push.permission = (request) => (request ? read(request) : new Promise((r) => (late = r)));
  const reading = S.readPushPermission();
  await P.turnOnPush();
  assert.equal(S.pushPermission(), "granted");
  late("prompt");
  await reading;
  assert.equal(S.pushPermission(), "granted");
  assert.equal(S.pushAsking(), false);
});

test("on the page: refused, or an ask that failed, registers nothing and holds nothing after", async () => {
  const { g, S } = await wired();
  g.answer = "denied";
  assert.equal(await S.askPushPermission(), "denied");
  g.answer = Promise.reject(new Error("gone"));
  await assert.rejects(S.askPushPermission());
  assert.equal(S.pushAsking(), false);
  assert.equal(S.pushPermission(), "denied");
  assert.ok(!g.calls.some(([c]) => c === "refresh"));
});

test("on the page: storage that cannot be read offers nothing, rather than at every start", async () => {
  const { g, P } = await wired();
  globalThis.localStorage = { getItem: () => { throw new Error("denied"); } };
  P.pushPromptReady(true);
  await settle();
  assert.equal(P.pushPrompt().up, false);
  assert.deepEqual(g.calls, []);
});
