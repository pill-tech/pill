// The words for a line that is down (`shell/hub.ts` `useSync`) are timed on screen only: nothing counts while the page
// is put away, and a page shown again starts each wait over, so an app brought back never opens on "Offline" and
// "Try again", nor on "Reconnecting", for a line that went while it was away and is being dialled now. A line that stays
// down on screen is said as before. With no network it is offline at once, but never where the hub is on this computer.
// Pure: Solid's own scheduler, a made-up page and clock.
//
//   node --test test/hub-hidden-timers.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";

// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createSignal, flush } = await import(SOLID);

const UP = { line: "open", ready: true, caughtUp: true, first: true, whole: true, rev: 5 };
const DOWN = { ...UP, line: "offline" };
const SYNCING = { ...UP, caughtUp: false };

/** The store over a made-up page, its line up; `t` mocks the clock. */
async function world(t, visibilityState = "visible", kind = "web") {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const page = Object.assign(new EventTarget(), { visibilityState });
  const win = new EventTarget();
  const keep = ["window", "document"].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  Object.defineProperty(globalThis, "window", { value: win, configurable: true, writable: true });
  Object.defineProperty(globalThis, "document", { value: page, configurable: true, writable: true });
  const [status, setStatus] = createSignal(UP, { ownedWrite: true });
  const resumes = new Set();
  const backgrounds = new Set();
  globalThis.__hubSync = { status, platform: { kind, onResume: (fn) => (resumes.add(fn), () => resumes.delete(fn)), onBackground: (fn) => (backgrounds.add(fn), () => backgrounds.delete(fn)) } };
  const H = await load("shell/hub", {
    "solid-js": `import { createEffect, createMemo, createRoot, createSignal, onCleanup, runWithOwner, untrack } from ${JSON.stringify(SOLID)};`,
    "../platform": "const getPlatform = () => globalThis.__hubSync.platform;",
    "../sync": "const status = () => globalThis.__hubSync.status(), link = () => 0, pairedRelay = () => false, the = () => { throw new Error('not started'); }, useRows = () => () => [];",
    "../thread/sharedRows": "const useSharedRows = () => ({ rows: () => [] });",
  });
  const sync = H.useSync();
  flush();
  t.after(() => {
    H.resetSync();
    for (const [k, d] of keep) {
      if (d) Object.defineProperty(globalThis, k, d);
      else delete globalThis[k];
    }
  });
  const see = (v) => {
    page.visibilityState = v;
    page.dispatchEvent(new Event("visibilitychange"));
    flush();
  };
  return {
    H,
    page,
    win,
    resumes,
    backgrounds,
    background: () => ([...backgrounds].forEach((fn) => fn()), flush()),
    resume: (info) => ([...resumes].forEach((fn) => fn(info)), flush()),
    fire: (type) => (win.dispatchEvent(new Event(type)), flush()),
    say: (s) => (setStatus(() => s), flush()),
    hide: () => see("hidden"),
    show: () => see("visible"),
    tick: (ms) => (t.mock.timers.tick(ms), flush()),
    /** What the chrome draws: the word, whether it is said yet, and the Offline bar. */
    now: () => (({ word, lingering, down, background }) => ({ word, lingering, down, background }))(sync()),
  };
}

test("on screen, a line down is said after 0.8 s, and offline after 20 s, as before", async (t) => {
  const w = await world(t);
  assert.deepEqual(w.now(), { word: "Connected", lingering: false, down: false, background: false });
  w.say(DOWN);
  w.tick(799);
  assert.deepEqual(w.now(), { word: "Reconnecting", lingering: false, down: false, background: false });
  w.tick(1);
  assert.equal(w.now().lingering, true);
  w.tick(19_199);
  assert.equal(w.now().down, false);
  w.tick(1);
  assert.deepEqual([w.now().word, w.now().down], ["Offline", true]);
});

test("a line that goes while the page is put away: nothing is timed until it is shown, then each wait runs from there", async (t) => {
  const w = await world(t);
  w.hide();
  w.say(DOWN);
  w.tick(10 * 60_000);
  assert.deepEqual([w.now().down, w.now().lingering], [false, false], "ten minutes away count for nothing");
  w.show();
  assert.deepEqual(w.now(), { word: "Reconnecting", lingering: false, down: false, background: false }, "the first frame back says nothing");
  // Back up before the first wait ends: never said.
  w.tick(700);
  w.say(UP);
  w.tick(60_000);
  assert.deepEqual(w.now(), { word: "Connected", lingering: false, down: false, background: false });
  // The same, and the line stays down: said, from the return.
  w.hide();
  w.say(DOWN);
  w.tick(60_000);
  w.show();
  w.tick(800);
  assert.equal(w.now().lingering, true);
  w.tick(19_199);
  assert.equal(w.now().down, false);
  w.tick(1);
  assert.equal(w.now().down, true);
});

test("a wait begun on screen and cut by the page put away starts over on the return; offline before, it is dialled again first", async (t) => {
  const w = await world(t);
  w.say(DOWN);
  w.tick(19_000);
  w.hide();
  w.tick(5_000);
  w.show();
  w.tick(1_500);
  assert.equal(w.now().down, false, "not the 19 s from before");
  w.tick(18_500);
  assert.equal(w.now().down, true);
  w.hide();
  w.show();
  assert.deepEqual([w.now().word, w.now().down, w.now().lingering], ["Reconnecting", false, false]);
});

test("a catch-up while away is not said on the first frame back either; one still going 0.8 s on is", async (t) => {
  const w = await world(t);
  w.hide();
  w.say(SYNCING);
  w.tick(30_000);
  w.show();
  assert.equal(w.now().lingering, false);
  w.tick(800);
  assert.deepEqual([w.now().word, w.now().lingering], ["Syncing", true]);
});

test("a page opened in the back times nothing until it is first shown; what is put up by hand is drawn whatever the page is", async (t) => {
  const w = await world(t, "hidden");
  w.say(DOWN);
  w.tick(60_000);
  assert.equal(w.now().down, false);
  w.H.showSyncState({ phase: "offline", initial: false });
  flush();
  assert.equal(w.now().down, true, "`__pill.showSync` as ever");
  w.H.showSyncState(null);
  flush();
  w.show();
  w.tick(20_000);
  assert.equal(w.now().down, true);
});

test("a return said only by `focus`, by `pageshow`, or by the app itself is a return: a line down is said from there", async (t) => {
  for (const [how, kind] of [["focus", "web"], ["pageshow", "web"], ["resume", "ios"], ["resume", "android"]]) {
    await t.test(`${how} (${kind})`, async (t) => {
      const w = await world(t, "visible", kind);
      w.hide();
      w.say(DOWN);
      w.tick(60_000);
      // Said while still put away, neither `focus` nor `pageshow` is a return.
      w.fire("focus");
      w.fire("pageshow");
      w.tick(30_000);
      assert.deepEqual([w.now().lingering, w.now().down], [false, false]);
      // On screen again, `visibilitychange` never said (the app's own word may even come before the web view knows).
      if (how !== "resume") w.page.visibilityState = "visible";
      if (how === "resume") w.resume({ fromBackground: true });
      else w.fire(how);
      assert.equal(w.now().lingering, false);
      w.tick(800);
      assert.deepEqual([w.now().word, w.now().lingering], ["Reconnecting", true]);
      w.tick(19_200);
      assert.deepEqual([w.now().word, w.now().down], ["Offline", true]);
      w.H.resetSync();
      assert.equal(w.resumes.size, 0, "let go with the store");
      assert.equal(w.backgrounds.size, 0);
    });
  }
});

test("the app put away with its page still hidden from before: nothing is timed there, as with the page's own word", async (t) => {
  for (const kind of ["ios", "android"]) {
    await t.test(kind, async (t) => {
      const w = await world(t, "visible", kind);
      w.hide();
      w.resume({ fromBackground: true });
      // In front, its page never saying so; then put away again, which only the app says.
      w.background();
      w.say(DOWN);
      w.tick(10 * 60_000);
      assert.deepEqual([w.now().lingering, w.now().down], [false, false], "ten minutes away count for nothing");
      w.resume({ fromBackground: true });
      w.tick(800);
      assert.deepEqual([w.now().word, w.now().lingering, w.now().down], ["Reconnecting", true, false]);
      w.tick(19_200);
      assert.equal(w.now().down, true, "timed from the return");
    });
  }
});

/** The page at `origin` on a computer the browser says is offline (or not), by the hub it kept, until the test ends. */
function browserAt(t, { origin, kept, onLine }) {
  const nav = { onLine };
  const set = {
    location: { origin },
    navigator: nav,
    localStorage: { getItem: (k) => (k === "pill.hub" && kept ? JSON.stringify(kept) : null) },
  };
  for (const [k, value] of Object.entries(set)) {
    const was = Object.getOwnPropertyDescriptor(globalThis, k);
    Object.defineProperty(globalThis, k, { value, configurable: true, writable: true });
    t.after(() => (was ? Object.defineProperty(globalThis, k, was) : delete globalThis[k]));
  }
  return nav;
}
const REMOTE = { url: "wss://studio.example/", device: "dev_1", token: "t" };

test("said to be offline, a hub on this computer: its line down is reconnecting first, and offline after 20 s", async (t) => {
  // WebKitGTK says `navigator.onLine === false` on some Linux computers whose own hub answers.
  for (const origin of ["http://127.0.0.1:7640", "http://localhost:7640"]) {
    await t.test(origin, async (t) => {
      const nav = browserAt(t, { origin, onLine: false });
      const w = await world(t);
      w.say(DOWN);
      assert.deepEqual([w.now().word, w.now().down], ["Reconnecting", false], "from the start");
      nav.onLine = true;
      w.fire("online");
      nav.onLine = false;
      w.fire("offline");
      assert.deepEqual([w.now().word, w.now().down], ["Reconnecting", false], "told by the event");
      w.tick(20_000);
      assert.deepEqual([w.now().word, w.now().down], ["Offline", true]);
    });
  }
});

test("said to be offline, a hub elsewhere: its line down is offline at once, and reconnecting once the network is back", async (t) => {
  for (const [what, page] of [
    ["at the hub's address", { origin: "https://studio.tail1.ts.net" }],
    ["a page here, moved to another device's Pill", { origin: "http://127.0.0.1:7640", kept: REMOTE }],
  ]) {
    await t.test(what, async (t) => {
      const nav = browserAt(t, { ...page, onLine: false });
      const w = await world(t);
      w.say(DOWN);
      assert.deepEqual([w.now().word, w.now().down], ["Offline", true], "from the start");
      nav.onLine = true;
      w.fire("online");
      assert.deepEqual([w.now().word, w.now().down], ["Reconnecting", false]);
      nav.onLine = false;
      w.fire("offline");
      assert.deepEqual([w.now().word, w.now().down], ["Offline", true], "told by the event");
    });
  }
});

test("a line that flaps under a message just sent: never said offline before 20 s down, its words changed once at most; the head and the line agree", async (t) => {
  const w = await world(t);
  const { sentWait } = await load("thread/pending");
  // A message on this device alone (`pendingFor`'s bubble, its queued row `local`), sent at 0 on the clock told here.
  const queued = [{ id: "cmd_1", text: "plan the launch", by: { kind: "member" }, local: true }];
  const drawn = [{ id: "pnd1", thread: "t", text: "plan the launch", mentions: [], at: 0, since: 0, qid: "cmd_1", held: true, local: true }];
  const seen = [];
  let at = 0;
  const go = (ms) => {
    for (let i = 0; i < ms; i += 50) {
      w.tick(50);
      at += 50;
      const { waits, says } = sentWait(queued, drawn, null, "warm", true, w.now(), at);
      const now = `${waits} | ${says ? [says.line, says.text].filter(Boolean).join(" · ") : ""}`;
      if (seen.at(-1) !== now) seen.push(now);
    }
  };
  go(600);
  // Each retry fails: dropped, dialled, dropped, over and over (sync/src/line.ts), for just under 20 s.
  for (let i = 0; i < 48; i++) {
    w.say(i % 2 ? { ...DOWN, line: "dialling" } : DOWN);
    go(400);
  }
  assert.deepEqual(seen, ["sending | ", "sending | Sending", "sending | Reconnecting · Sending"]);
  go(1_000);
  assert.equal(seen.at(-1), "unsent | Waiting to send", "down for 20 s: said so");
  assert.equal(seen.length, 4);
  // Back: the hub is reached, and it is being sent.
  w.say(UP);
  go(50);
  assert.equal(seen.at(-1), "sending | Sending");
});
