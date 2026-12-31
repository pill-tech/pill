// The app's own update beside an add of its AppImage to Applications, in the banner itself (`UpdateBanner`,
// shell/Update.tsx) with the toasts' real model on a clock of the test's. "1.1.0 ready" on the toast: its Restart
// waits for an add for as long as the toast is up, which is until it is pressed or put off. What the hub says of the
// desktop app that runs it, on any other screen, is said on the same toast. And an update of the app never begins by
// itself beside an add, nor before the restart the add ends in.

import { test } from "node:test";
import assert from "node:assert/strict";
import { loadMany } from "./ts.mjs";

let now = 1_000_000;
Date.now = () => now;
let timers = [];
const clock = { now: () => now, set: (fn, ms) => (timers.push({ fn, at: now + ms }), timers.at(-1)), clear: (t) => void (timers = timers.filter((x) => x !== t)) };

Object.assign(globalThis, { __role: "owner", __acts: [], __hub: null, __available: null });
const at = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const { createRoot, flush } = await import(at);
const [{ UpdateBanner, UPDATE_TOAST }, { setAppImage, setRestartSoon }, { createToastModel }, { TOAST_ACTION_MS }] = await loadMany(["shell/Update", "shell/appImage", "kit/toastModel", "kit/say"], {
  "solid-js": `import { createEffect, createSignal, onCleanup, untrack } from "${at}";`,
  "../features": "const hasFeature = () => true;",
  "../sync": "const status = () => null, lineDown = () => false, neverWent = () => false, useRow = () => () => ({ role: globalThis.__role }), useRowsLoaded = () => ({ rows: () => [], loaded: () => true });",
  "../model": "const useModel = () => ({ workspace: () => ({ release_channel: 'stable' }) });",
  "../fleet/data": `import { createSignal as signal } from "${at}"; const [tick, bump] = signal(0, { ownedWrite: true }); globalThis.__moved = () => bump((n) => n + 1); const live = () => false, act = (name) => (globalThis.__acts.push(name), Promise.resolve({ ok: true })), updateFields = () => (tick(), { available: globalThis.__available ? { version: globalThis.__available } : null, rollout: null, autoUpdate: 'auto', autoDownload: true, desktop: globalThis.__hub ?? null });`,
  "../settings/notificationsModel": "const prefsOf = () => ({ updatesInApp: true });",
  "../route": "const go = () => {}, phone = () => false, place = () => ({ screen: { kind: 'home' } }), settingsAt = () => ({});",
  "../dictation/record": "const dictation = () => 'idle';",
  "../kit/Toast": "const dismissToast = (id) => globalThis.__toasts.dismiss(id), isToastOpen = (id) => globalThis.__toasts.isOpen(id), toast = (o) => globalThis.__toasts.show(o);",
  "./whatsNewState": "const MODAL = '[aria-modal]', stampReload = () => {};",
  "./dockOn": "const dockSettled = () => true;",
  "./Announcer": "const announce = () => {};",
  "./unsaved": "const unsaved = () => false;",
  "./typing": "const isTypingActive = () => false;",
  "../platform": "const screensComeWithApp = () => false;",
  "../ui": "const str = (v) => String(v ?? '');",
});

let drawn = [];
const toasts = (globalThis.__toasts = createToastModel((items) => (drawn = items), clock, { exitMs: 0 }));
const UPDATE = { current_version: "1.0.1", channel: "stable", channel_pinned: false, install_mode: "self_update", phase: "idle", version: null, published_at: null, notes: null, bytes_done: null, bytes_total: null, checked_at: 1, error_code: null };
let update = UPDATE;
let hear = () => {};
let asked = [];
const answer = (name) => () => (asked.push(name), Promise.resolve(update));
globalThis.__PILL_TEST__ = true;
globalThis.__PILL_TEST_UPDATER__ = { getState: () => Promise.resolve(update), checkNow: answer("checkNow"), download: answer("download"), cancel: answer("cancel"), restartToUpdate: answer("restartToUpdate"), setChannel: answer("setChannel"), onState: (cb) => ((hear = cb), () => {}) };

const settle = async () => {
  for (let i = 0; i < 5; i++) await new Promise((done) => setTimeout(done, 0)), flush();
};
const updater = async (to) => (hear((update = { ...UPDATE, ...to })), await settle());
const image = async (state) => (setAppImage({ state }), await settle());
const pass = async (ms) => {
  const end = now + ms;
  for (let next; (next = timers.filter((t) => t.at <= end).sort((a, b) => a.at - b.at)[0]); ) {
    timers = timers.filter((t) => t !== next);
    now = next.at;
    next.fn();
  }
  now = end;
  await settle();
};
const toast = () => drawn.find((t) => t.id === UPDATE_TOAST && t.on);
const restart = () => toast()?.actions[0];

/** The banner up from the start: nothing staged, nothing added. */
async function banner(run) {
  asked = [];
  await updater({});
  await image("not_added");
  setRestartSoon(false);
  const leave = createRoot((dispose) => (UpdateBanner(), dispose));
  await settle();
  try {
    await run();
  } finally {
    leave();
    toasts.release("hover");
    await settle();
  }
}

test("the toast stays past any toast's time, and its Restart waits while an add goes on", () =>
  banner(async () => {
    await updater({ phase: "ready", version: "1.0.2" });
    assert.deepEqual([restart()?.label, restart()?.disabled, toast()?.subtitle], ["Restart", false, "Pending restart"]);
    await pass(TOAST_ACTION_MS * 5);
    assert.ok(toast(), "it left by itself");
    await image("adding");
    assert.deepEqual([restart()?.label, restart()?.disabled], ["Restart", true]);
    await pass(TOAST_ACTION_MS * 3);
    await image("not_added");
    assert.equal(restart()?.disabled, false);
  }));

test("a toast put away is not put up again, for an add or for anything else said of the same update", () =>
  banner(async () => {
    await updater({ phase: "ready", version: "1.0.4" });
    assert.ok(toast());
    toasts.dismiss(UPDATE_TOAST, true);
    await settle();
    await image("adding");
    assert.equal(toast(), undefined, "put away");
    await image("not_added");
    await updater({ phase: "ready", version: "1.0.4", checked_at: 2 });
    assert.equal(toast(), undefined, "another look at the same");
    await updater({ phase: "ready", version: "1.0.7" });
    assert.ok(toast(), "a newer one is another matter");
  }));

test("one that restarts by itself is not said to wait, and called off it is again", () =>
  banner(async () => {
    await updater({ phase: "ready", version: "1.0.8", restart_at: now + 30_000 });
    assert.equal(toast(), undefined, "the countdown says it (DesktopCountdown.tsx)");
    await updater({ phase: "ready", version: "1.0.8", restart_at: null });
    assert.equal(restart()?.label, "Restart", "called off on another screen");
  }));

/** The hub's word of the desktop app that runs it, on a screen that is not that app (`desktop_update`). */
const hubSays = async (to) => ((globalThis.__hub = to && { phase: "ready", running_version: "1.0.1", available_version: "1.1.0", install_mode: "self_update", can_restart: true, unproven: false, held: false, ...to }), globalThis.__moved(), await settle());

test("on another screen of its hub: never only available once in hand, a restart for the owner alone, and why it waits", () =>
  banner(async () => {
    // Another computer's Pill, connected to that hub: its own shell has nothing to say of it.
    const no = () => Promise.resolve({ ok: false, why: "busy" });
    globalThis.__PILL_DESKTOP__ = { workspace: { version: 1, mode: "connected", computer: "Laptop", local: "used", name: "Studio", entry: null, fault: null, connect: no, disconnect: no, useThisComputer: no, retry: no, rename: no } };
    globalThis.__available = "1.1.0";
    await hubSays(null);
    assert.match(toast()?.text ?? "", /1\.1\.0 is available/, "a hub that says nothing of it");
    for (const phase of ["downloading", "verifying", "restarting"]) {
      await hubSays({ phase, can_restart: false });
      assert.equal(toast(), undefined, phase);
    }
    await hubSays({ can_restart: false, unproven: true });
    assert.deepEqual([toast()?.text, toast()?.subtitle, restart()?.label], ["1.1.0 ready", "Settling after last update", "View update"]);
    await hubSays({});
    assert.deepEqual([toast()?.subtitle, restart()?.label], ["Desktop app · Pending restart", "Restart"], "drawn again as it can be put in");
    globalThis.__role = "member";
    await hubSays({});
    assert.deepEqual([toast()?.subtitle, restart()?.label], ["Desktop app · Pending restart", "View update"], "another member's to see, not to press");
    globalThis.__role = "owner";
    await hubSays({});
    restart().run();
    await settle();
    assert.deepEqual(globalThis.__acts, ["fleet.desktop_restart"]);
    assert.deepEqual(asked, [], "this app's own updater was asked");
    globalThis.__available = null;
    delete globalThis.__PILL_DESKTOP__;
    await hubSays(null);
  }));

// Review 1, Minor 3: the add's end offers the update and the restart at once.
test("no update begins by itself beside an add, nor before the restart it ends in", () =>
  banner(async () => {
    setRestartSoon(true);
    await image("adding");
    await updater({ phase: "available", version: "1.0.5" });
    await image("restart_pending");
    await image("restarting");
    assert.deepEqual(asked, [], "the restart comes first");
    // It did not come to a restart: the update is taken then.
    await image("restart_pending");
    assert.deepEqual(asked, []);
    setRestartSoon(false);
    await settle();
    assert.deepEqual(asked, ["download"]);
  }));

test("an add no page asked for holds an update back for as long as it goes on", () =>
  banner(async () => {
    await image("adding");
    await updater({ phase: "available", version: "1.0.6" });
    assert.deepEqual(asked, []);
    await image("error");
    assert.deepEqual(asked, ["download"]);
  }));
