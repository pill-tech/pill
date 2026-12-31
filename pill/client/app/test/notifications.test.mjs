// Mobile M5: the platform bridge's runtime (`src/platform/bridgeRuntime.ts`) over a stand-in device and line, the
// Settings model (`src/settings/notificationsModel.ts`), and the page's sources held to the UUX ledger. Pure: no page,
// no hub.
//
//   node --test test/notifications.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// A screen of Settings is read as the English it says; the shell is read with its keys.
const source = (path) => ((text) => (path.startsWith("settings/") ? asEnglish(text) : text))(readFileSync(resolve(SRC, path), "utf8"));
const [rt, model, qr] = await loadMany(["platform/bridgeRuntime", "settings/notificationsModel", "platform/quickReply"]);
const offer = await load("shell/mobilePushPromptLogic");
const foreground = await load("platform/foreground", { "../platform": "const getPlatform = () => null;" });
const chat = await load("chat/inApp", { "../times": "const hm = () => '';" });
const [{ shell: SHELL_WORDS }] = await loadMany(["i18n/catalogs/en/shell"]);
const tick = () => new Promise((r) => setTimeout(r, 0));
const settle = async () => {
  for (let i = 0; i < 6; i++) await tick();
};

// ------------------------------------------------------------------ a stand-in device and line

/** A clock run by hand: `advance` fires every timer due, in order. */
function fakeClock(start = 1_000_000) {
  let t = start;
  const timers = new Set();
  const add = (ms, fn, every) => {
    const x = { at: t + ms, fn, every };
    timers.add(x);
    return () => timers.delete(x);
  };
  return {
    now: () => t,
    after: (ms, fn) => add(ms, fn, 0),
    every: (ms, fn) => add(ms, fn, ms),
    timers,
    async advance(ms) {
      const end = t + ms;
      for (;;) {
        const next = [...timers].filter((x) => x.at <= end).sort((a, b) => a.at - b.at)[0];
        if (!next) break;
        t = next.at;
        if (next.every) next.at += next.every;
        else timers.delete(next);
        next.fn();
        await settle();
      }
      t = end;
    },
  };
}

function listeners() {
  const set = new Set();
  const on = (fn) => (set.add(fn), () => set.delete(fn));
  return { set, on, fire: (...a) => [...set].forEach((fn) => fn(...a)) };
}

function standIn(kind = "desktop", over = {}) {
  const said = { focus: [], register: [], unregister: 0, shown: [], dismissed: [], badges: [], answered: [], opened: [], shared: [], paired: [], unregisteredDevice: 0, toasts: [], metas: [], unsaid: [] };
  const notify = listeners();
  const dismiss = listeners();
  const resume = listeners();
  const background = listeners();
  const token = listeners();
  const links = listeners();
  const taps = listeners();
  const focusL = listeners();
  const inset = listeners();
  const caught = listeners();
  const docEvents = new Map();
  const doc = {
    visibilityState: "visible",
    hasFocus: () => true,
    addEventListener: (t, fn) => docEvents.set(t, fn),
    removeEventListener: (t) => docEvents.delete(t),
  };
  const winEvents = new Map();
  const win = { addEventListener: (t, fn) => winEvents.set(t, fn), removeEventListener: (t) => winEvents.delete(t) };
  // `asks`: the copy's asks by id (one not there reads as none, `null`); `unknown`: ids the copy can't say of in time.
  const state = { permission: "granted", answers: [], share: null, launch: null, wanted: true, ids: { hub: "a".repeat(32), device: "dev_1" }, focused: false, asks: {}, unknown: new Set() };
  const clock = fakeClock();
  // This stand-in's own owner prompts (never the app's shared ones): a test says when one is up and when it ended.
  const prompts = { busy: 0, endedAt: Number.NEGATIVE_INFINITY };
  const platform = {
    kind,
    connectOnly: kind === "ios" || kind === "android",
    push: {
      permission: async () => state.permission,
      register: async (hub, device) => ({ provider: "apns", token: `tok-${hub.length}-${device}`, environment: "production", pushPub: "P".repeat(43), pushKeyId: "0123456789abcdef" }),
      unregister: async () => (said.unregisteredDevice++, true),
      takeQuickAnswers: async () => state.answers.splice(0),
      notifyLocal: async (n) => (said.shown.push(n), true),
      onTokenChange: token.on,
      dismiss: async (c) => void said.dismissed.push(c),
      setBadge: async (n) => void said.badges.push(n),
      onTap: taps.on,
    },
    biometrics: { available: async () => "none", authenticate: async () => false },
    scanQr: async () => null,
    haptics: { impact: async () => {}, notify: async () => {} },
    share: { out: async () => false, pending: async () => state.share },
    keyboard: { inset: async () => 0, onInset: inset.on },
    voice: { requestPermission: async () => "denied" },
    links: { launch: async () => state.launch, onOpen: links.on },
    onResume: resume.on,
    onBackground: background.on,
    ...(kind === "desktop" ? { focus: { isFocused: async () => state.focused, onChange: focusL.on } } : {}),
    ...over,
  };
  const deps = {
    platform,
    line: {
      sendFocus: (f, s) => said.focus.push([f, s]),
      registerPush: (r) => said.register.push(r),
      unregisterPush: () => said.unregister++,
      onNotify: notify.on,
      onNotifyDismiss: dismiss.on,
    },
    askRow: async (id) => (state.unknown.has(id) ? undefined : (state.asks[id] ?? null)),
    answer: async (ask, part, value) => (said.answered.push([ask, part, value]), true),
    open: (t) => said.opened.push(t),
    openShare: (p) => said.shared.push(p),
    pair: (l) => said.paired.push(l),
    ids: () => state.ids,
    pushWanted: () => state.wanted,
    onCaughtUp: caught.on,
    say: (title, open, meta) => (said.toasts.push(meta.body ? [title, open, meta.body] : open ? [title, open] : [title]), said.metas.push(meta)),
    unsay: (c) => said.unsaid.push(c),
    clock,
    prompts,
    doc,
    win,
  };
  return { deps, said, state, clock, prompts, fire: { notify: notify.fire, dismiss: dismiss.fire, resume: resume.fire, background: background.fire, token: token.fire, link: links.fire, tap: taps.fire, focus: focusL.fire, inset: inset.fire, caught: caught.fire }, docEvents, winEvents, doc };
}

// ------------------------------------------------------------------ focus

test("focus: the desktop's window says it, the hub is told each change once, with the surface", async () => {
  const s = standIn("desktop");
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.deepEqual(s.said.focus, [[false, "desktop"]]);
  s.fire.focus(true);
  s.fire.focus(true);
  s.fire.focus(false);
  assert.deepEqual(s.said.focus, [[false, "desktop"], [true, "desktop"], [false, "desktop"]]);
  r.stop();
  s.fire.focus(true);
  assert.equal(s.said.focus.length, 3, "nothing after stop");
});

test("focus: a browser by its page (visible and focused), a phone as mobile, told again as it hides and comes back", async () => {
  const s = standIn("web");
  rt.startBridgeRuntime(s.deps);
  assert.deepEqual(s.said.focus, [[true, "web"]]);
  s.doc.visibilityState = "hidden";
  s.docEvents.get("visibilitychange")();
  s.doc.visibilityState = "visible";
  s.doc.hasFocus = () => false;
  s.winEvents.get("focus")();
  s.doc.hasFocus = () => true;
  s.winEvents.get("focus")();
  assert.deepEqual(s.said.focus, [[true, "web"], [false, "web"], [true, "web"]]);
  const p = standIn("ios");
  rt.startBridgeRuntime(p.deps);
  assert.deepEqual(p.said.focus[0], [true, "mobile"]);
  p.winEvents.get("pagehide")();
  assert.deepEqual(p.said.focus.at(-1), [false, "mobile"]);
  assert.equal(rt.surfaceOf("android"), "mobile");
});

test("IM-2 R-1 focus: a phone launched cold (or from a notification) is in use before any touch; a blur takes it away until it is back", async () => {
  for (const kind of ["ios", "android"]) {
    // WebKit on iOS says no focus until the page is first touched.
    const told = [];
    const p = standIn(kind);
    p.doc.hasFocus = () => false;
    const r = rt.startBridgeRuntime({ ...p.deps, onFocus: (f) => told.push(f) });
    assert.deepEqual(p.said.focus, [[true, "mobile"]], `${kind}: in use at launch`);
    assert.deepEqual(told, [true], `${kind}: the page is told, so the open chat reads at once`);
    assert.equal(r.focused(), true);
    // The chat opened from the tap is said as in use at once.
    r.showing(rt.IN_APP_SURFACE);
    assert.deepEqual(p.said.focus.at(-1), [true, "in-app"]);
    // Focus into a frame of the page (an HTML view, a View): the top window blurs, the page still has focus, in use.
    p.doc.hasFocus = () => true;
    p.winEvents.get("blur")();
    assert.deepEqual(told, [true], `${kind}: a frame taking focus keeps it in use`);
    p.docEvents.get("visibilitychange")();
    assert.deepEqual(told, [true]);
    // Android's shade pulled down over it: focus leaves the page, not in use, until the window has focus again.
    p.doc.hasFocus = () => false;
    p.winEvents.get("blur")();
    assert.deepEqual(told, [true, false]);
    p.docEvents.get("visibilitychange")();
    assert.deepEqual(told, [true, false], `${kind}: still visible, still blurred`);
    p.winEvents.get("focus")();
    assert.deepEqual(told, [true, false, true]);
    // Blurred, then away and back: in use again with no touch.
    p.winEvents.get("blur")();
    p.doc.visibilityState = "hidden";
    p.docEvents.get("visibilitychange")();
    p.doc.visibilityState = "visible";
    p.docEvents.get("visibilitychange")();
    assert.deepEqual(told, [true, false, true, false, true]);
    // Brought back by the app (a resume) after a blur: in use again too.
    p.winEvents.get("blur")();
    p.fire.resume();
    assert.deepEqual(told, [true, false, true, false, true, false, true]);
    assert.equal(r.focused(), true);
    // Hidden: never in use.
    p.doc.visibilityState = "hidden";
    p.docEvents.get("visibilitychange")();
    assert.equal(r.focused(), false);
    r.stop();
  }
  // A browser still asks its page.
  const w = standIn("web");
  w.doc.hasFocus = () => false;
  rt.startBridgeRuntime(w.deps);
  assert.deepEqual(w.said.focus, [[false, "web"]]);
});

test("IM-2 focus: the In-app chat on screen is said at once as the in-app surface while in use; closed, this device's own", async () => {
  const s = standIn("web");
  const r = rt.startBridgeRuntime(s.deps);
  assert.deepEqual(s.said.focus, [[true, "web"]]);
  r.showing(rt.IN_APP_SURFACE);
  r.showing(rt.IN_APP_SURFACE);
  assert.deepEqual(s.said.focus, [[true, "web"], [true, "in-app"]], "told once, at once");
  // Away and back with the chat still open: the chat is what is in use again.
  s.doc.visibilityState = "hidden";
  s.docEvents.get("visibilitychange")();
  s.doc.visibilityState = "visible";
  s.docEvents.get("visibilitychange")();
  assert.deepEqual(s.said.focus.slice(2), [[false, "in-app"], [true, "in-app"]]);
  r.showing(null);
  assert.deepEqual(s.said.focus.at(-1), [true, "web"]);
  // The page is told each change of use too (once, as the hub is), so the In-app chat reads only while in use.
  const told = [];
  const w = standIn("web");
  rt.startBridgeRuntime({ ...w.deps, onFocus: (f) => told.push(f) });
  w.doc.visibilityState = "hidden";
  w.docEvents.get("visibilitychange")();
  w.docEvents.get("visibilitychange")();
  w.doc.visibilityState = "visible";
  w.docEvents.get("visibilitychange")();
  assert.deepEqual(told, [true, false, true]);
  // Not in use: nothing told until it is, then with the chat.
  const d = standIn("desktop");
  const q = rt.startBridgeRuntime(d.deps);
  await settle();
  q.showing(rt.IN_APP_SURFACE);
  assert.deepEqual(d.said.focus, [[false, "desktop"]]);
  d.fire.focus(true);
  assert.deepEqual(d.said.focus.at(-1), [true, "in-app"]);
});

// ------------------------------------------------------------------ notifications

test("notify: shown by the desktop only while it is not in front, never twice when focused; dismiss and badge follow", async () => {
  const s = standIn("desktop");
  rt.startBridgeRuntime(s.deps);
  await settle();
  s.fire.notify({ v: 1, id: "ntf_1", kind: "thread_done", title: "Done", body: "It finished", deep_link: "pill://thread/thr_1", collapse_id: "thread:thr_1", badge: 2, sound: "none" });
  assert.deepEqual(s.said.shown, [{ title: "Done", body: "It finished", deepLink: "pill://thread/thr_1", tag: "thread:thr_1", id: "ntf_1", sound: "none", badge: 2 }]);
  assert.deepEqual(s.said.badges, [2]);
  // In front: no OS alert at all (the badge still kept); an agent's ping, with no page of its own, said in the app.
  s.fire.focus(true);
  s.fire.notify({ v: 1, id: "ntf_2", kind: "agent_ping", title: "Ping", badge: 3 });
  assert.equal(s.said.shown.length, 1);
  assert.deepEqual(s.said.badges, [2, 3]);
  assert.deepEqual(s.said.toasts, [["Ping"]]);
  // A thread done in front says nothing: its page says it.
  s.fire.notify({ v: 1, id: "ntf_2b", kind: "thread_done", title: "Done", deep_link: "pill://thread/thr_1" });
  assert.equal(s.said.toasts.length, 1);
  // An ask raised while in front is said in the app too (#19748, item 12): the toast names it, with Answer where it links.
  s.fire.notify({ v: 1, id: "ntf_2c", kind: "inbox_ask_blocking", title: "Approve deploy" });
  assert.deepEqual(s.said.toasts.at(-1), ["Approve deploy"]);
  assert.equal(s.said.toasts.length, 2);
  // A pairing link from the hub is never put on a notification.
  s.fire.focus(false);
  s.fire.notify({ v: 1, id: "ntf_3", kind: "inbox_notice", title: "x", deep_link: "pill://pair?relay=https://pill.link&hub=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa#k=x&t=y" });
  assert.equal(s.said.shown.at(-1).deepLink, undefined);
  // A `dismiss` kind is never shown.
  s.fire.notify({ v: 1, id: "ntf_4", kind: "dismiss", collapse_id: "ask:a" });
  assert.equal(s.said.shown.length, 2);
  s.fire.dismiss({ collapse_id: "ask:ask_1", badge: 0 });
  assert.deepEqual(s.said.dismissed, ["ask:ask_1"]);
  assert.equal(s.said.badges.at(-1), 0);
  // One that names nothing sets the badge alone.
  s.fire.dismiss({ collapse_id: "", badge: 4 });
  assert.deepEqual(s.said.dismissed, ["ask:ask_1"]);
  assert.equal(s.said.badges.at(-1), 4);
});

test("notify: a phone shows none of the line's (its pushes are the OS's), however it stands", async () => {
  const s = standIn("android");
  rt.startBridgeRuntime(s.deps);
  s.doc.visibilityState = "hidden";
  s.docEvents.get("visibilitychange")();
  s.fire.notify({ v: 1, id: "n", kind: "thread_done", title: "Done" });
  s.fire.notify({ v: 1, id: "n2", kind: "agent_ping", title: "Ping" });
  assert.deepEqual(s.said.shown, []);
  assert.deepEqual(s.said.toasts, [], "not in front: the OS's push says it");
});

test("notify: Send a test (an agent ping) pressed on a screen in front is said there, with Open when it links somewhere", async () => {
  for (const kind of ["web", "desktop", "ios", "android"]) {
    const s = standIn(kind);
    s.state.focused = true;
    rt.startBridgeRuntime(s.deps);
    await settle();
    s.fire.notify({ v: 1, id: "t", kind: "agent_ping", title: "Test notification", body: "It works", deep_link: "pill://thread/thr_7" });
    assert.deepEqual(s.said.toasts, [["Test notification", { kind: "thread", id: "thr_7" }, "It works"]], kind);
    // A pairing link is never an Open action.
    s.fire.notify({ v: 1, id: "t2", kind: "agent_ping", title: "x", deep_link: "pill://pair?relay=https://pill.link&hub=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa#k=x&t=y" });
    assert.deepEqual(s.said.toasts.at(-1), ["x"], kind);
    assert.deepEqual(s.said.shown, [], kind);
  }
});

test("notify: the hub's words are said as they came, in a banner and in the app, never read as markdown again", async () => {
  // The hub reads an agent's markdown as plain words once (pill_proto's plain_markdown.rs); what it sends is words, so a code
  // span's own marks it kept (`src/*.rs`, `__init__.py`, `<br>`, `# TODO`, a diff's `- old` / `+ new`) stay.
  const sent = [
    { kind: "agent_ping", title: "Glob src/*.rs and tests/*.rs", body: "Fix __init__.py import order" },
    { kind: "inbox_notice", title: "Inbox", body: "Strip the <br> tags\n# TODO keep the hashes" },
    { kind: "agent_ping", title: "Diff", body: "- old\n+ new\n**bold** stays *as sent*" },
  ];
  for (const kind of ["web", "desktop"]) {
    const s = standIn(kind);
    rt.startBridgeRuntime(s.deps);
    await settle();
    if (kind === "web") {
      s.doc.visibilityState = "hidden";
      s.docEvents.get("visibilitychange")();
    }
    // Not in front: the system's banner, word for word.
    sent.forEach((n, i) => {
      s.fire.notify({ v: 1, id: `n${i}`, ...n });
      assert.deepEqual(s.said.shown.at(-1), { title: n.title, body: n.body, id: `n${i}` }, `${kind} ${JSON.stringify(n)}`);
    });
    // In front: the app's own toast, word for word.
    if (kind === "web") {
      s.doc.visibilityState = "visible";
      s.docEvents.get("visibilitychange")();
    } else s.fire.focus(true);
    s.fire.notify({ v: 1, id: "n9", kind: "inbox_ask_blocking", title: "Glob src/*.rs and tests/*.rs?", body: "Strip the <br> tags in __init__.py", deep_link: "pill://inbox/ask_1" });
    assert.deepEqual(s.said.toasts.at(-1), ["Glob src/*.rs and tests/*.rs?", { kind: "inbox", id: "ask_1" }, "Strip the <br> tags in __init__.py"], kind);
  }
});

test("focus: a screen in front says so again every 10 minutes (the hub forgets one after 30); one away says nothing more", async () => {
  const s = standIn("web");
  const r = rt.startBridgeRuntime(s.deps);
  assert.deepEqual(s.said.focus, [[true, "web"]]);
  await s.clock.advance(rt.FOCUS_AGAIN_MS * 3);
  assert.deepEqual(s.said.focus, Array(4).fill([true, "web"]));
  s.doc.visibilityState = "hidden";
  s.docEvents.get("visibilitychange")();
  await s.clock.advance(rt.FOCUS_AGAIN_MS * 3);
  assert.deepEqual(s.said.focus.at(-1), [false, "web"]);
  assert.equal(s.said.focus.length, 5);
  r.stop();
  assert.equal([...s.clock.timers].length, 0, "no timer left after stop");
});

// ------------------------------------------------------------------ links, taps and shares

/** A phone put away and back, as its app says it, with its web view still saying hidden. */
function backStillHidden(s) {
  s.doc.visibilityState = "hidden";
  s.docEvents.get("visibilitychange")();
  s.fire.background();
  s.fire.resume({ fromBackground: true });
}

test("focus: a phone back in front as the app says it, its page still hidden, is in use and says so again; the page shown late says nothing more", async () => {
  for (const kind of ["ios", "android"]) {
    const told = [];
    const s = standIn(kind);
    const r = rt.startBridgeRuntime({ ...s.deps, onFocus: (f) => told.push(f) });
    backStillHidden(s);
    assert.equal(r.focused(), true, kind);
    assert.deepEqual(s.said.focus, [[true, "mobile"], [false, "mobile"], [true, "mobile"]], kind);
    assert.deepEqual(told, [true, false, true], kind);
    await s.clock.advance(rt.FOCUS_AGAIN_MS);
    assert.deepEqual(s.said.focus.slice(3), [[true, "mobile"]], `${kind}: said again before the hub forgets it`);
    s.winEvents.get("focus")();
    s.fire.resume({ fromBackground: false });
    s.doc.visibilityState = "visible";
    s.docEvents.get("visibilitychange")();
    assert.equal(r.focused(), true, kind);
    assert.equal(s.said.focus.length, 4, `${kind}: never said twice`);
    r.stop();
  }
});

test("focus: a phone in use over a hidden page is away at the next word of it, and stays away until it is back", async () => {
  const ends = {
    background: (s) => s.fire.background(),
    pagehide: (s) => s.winEvents.get("pagehide")(),
    visibilitychange: (s) => s.docEvents.get("visibilitychange")(),
  };
  for (const kind of ["ios", "android"]) {
    for (const [what, end] of Object.entries(ends)) {
      const s = standIn(kind);
      const r = rt.startBridgeRuntime(s.deps);
      backStillHidden(s);
      assert.equal(r.focused(), true, `${kind}, ${what}`);
      const before = s.said.focus.length;
      end(s);
      assert.equal(r.focused(), false, `${kind}, ${what}`);
      // The return it was believed for is over: nothing said while the page is still hidden brings it back.
      r.refreshFocus();
      s.winEvents.get("focus")();
      await s.clock.advance(rt.FOCUS_AGAIN_MS);
      assert.equal(r.focused(), false, `${kind}, ${what}`);
      assert.deepEqual(s.said.focus.slice(before), [[false, "mobile"]], `${kind}, ${what}: said once`);
      s.fire.resume({ fromBackground: true });
      assert.equal(r.focused(), true, `${kind}, ${what}: the next return`);
      r.stop();
    }
  }
});

/** The window's focus gone: into a frame of the page (`inPage`), or out of it (the shade, a system prompt). */
function blur(s, inPage = false) {
  s.doc.hasFocus = () => inPage;
  s.winEvents.get("blur")();
}

test("focus: over a hidden page a blur is a blur alone: a frame taking focus changes nothing, the shade down and up is away and back", async () => {
  for (const kind of ["ios", "android"]) {
    const s = standIn(kind);
    const r = rt.startBridgeRuntime(s.deps);
    backStillHidden(s);
    await settle();
    const before = s.said.focus.length;
    const registered = s.said.register.length;
    blur(s, true);
    assert.equal(r.focused(), true, `${kind}: focus into a frame of the page`);
    assert.equal(s.said.focus.length, before, `${kind}: nothing said`);
    // The shade down, then up with the window's focus alone.
    blur(s);
    assert.equal(r.focused(), false, `${kind}: under the shade`);
    r.refreshFocus();
    assert.equal(r.focused(), false, `${kind}: still under it`);
    s.winEvents.get("focus")();
    assert.equal(r.focused(), true, `${kind}: the shade up`);
    // The shade down, then up with the app's word alone: the blur is over, as over a page shown.
    blur(s);
    s.fire.resume({ fromBackground: false });
    assert.equal(r.focused(), true, `${kind}: up, as the app says it`);
    await settle();
    assert.equal(s.said.register.length, registered + 1, `${kind}: a return, as over a page shown`);
    assert.deepEqual(s.said.focus.slice(before), [[false, "mobile"], [true, "mobile"], [false, "mobile"], [true, "mobile"]], kind);
    // Put away from under the shade: the focus alone never brings it back.
    blur(s);
    s.fire.background();
    s.winEvents.get("focus")();
    assert.equal(r.focused(), false, `${kind}: put away`);
    r.stop();
  }
});

test("App lock: its prompt blurring a phone back over a hidden page leaves it in use once it opens, with no resume", async () => {
  for (const kind of ["ios", "android"]) {
    // The lock may open before the window has focus again, or after.
    for (const focusFirst of [false, true]) {
      const s = standIn(kind);
      let locked = true;
      s.deps.isLocked = () => locked;
      const r = rt.startBridgeRuntime(s.deps);
      backStillHidden(s);
      blur(s);
      assert.equal(r.focused(), false, kind);
      const steps = [() => ((locked = false), r.refreshFocus()), () => s.winEvents.get("focus")()];
      if (focusFirst) steps.reverse();
      steps[0]();
      assert.equal(r.focused(), false, `${kind}: both are needed`);
      steps[1]();
      assert.equal(r.focused(), true, `${kind}: opened`);
      assert.deepEqual(s.said.focus, [[false, "mobile"], [true, "mobile"]], `${kind}: said once`);
      r.stop();
    }
  }
});

/** The shell's own lines that keep `visible` once the app is drawn (`shell/BridgeRuntime.tsx`), over the signal here. */
function followFront(fg, setVisible) {
  const lines = source("shell/BridgeRuntime.tsx").match(/\n( {4}const offFront = onForegroundEvent\([^]*?)\n {4}\/\/ Locked as the app goes to the back;/)?.[1];
  assert.ok(lines, "the shell's lines are found");
  return new Function("onForegroundEvent", "isForeground", "setVisible", `${lines}\nreturn offFront;`)(fg.onEvent, fg.isForeground, setVisible);
}

/**
 * `standIn` with a page several can listen to, as the app has it: the runtime and the foreground signal over one page.
 * `page`: what the page says as the shell is set up. `gap`: what happens from there until the shell listens (`onSettled`).
 */
function shared(kind, { page = "visible", gap, ...over } = {}) {
  const s = standIn(kind);
  const doc = Object.assign(new EventTarget(), { visibilityState: page, hasFocus: () => true });
  const win = new EventTarget();
  Object.assign(s.deps, { doc, win }, over);
  const phone = kind === "ios" || kind === "android";
  const fg = foreground.createForeground(() => ({ document: doc, window: win, platform: phone ? s.deps.platform : null }));
  // Heard from before the first screen and for the app's life, as main.tsx has it.
  fg.onEvent(() => {});
  // As `shell/BridgeRuntime.tsx` holds them.
  const now = { focused: false, visible: fg.isForeground() };
  const says = {
    see: (v) => ((doc.visibilityState = v), doc.dispatchEvent(new Event("visibilitychange"))),
    win: (type, more = {}) => win.dispatchEvent(Object.assign(new Event(type), more)),
  };
  const setup = now.visible;
  gap?.({ fire: s.fire, ...says });
  const offFront = followFront(fg, (v) => (now.visible = v));
  const r = rt.startBridgeRuntime({ ...s.deps, isForeground: fg.isForeground, onFocus: (f) => (now.focused = f) });
  return {
    ...s,
    ...says,
    doc,
    r,
    now,
    /** `visible` as the shell's setup read it. */
    setup,
    inUse: (over = {}) => chat.chatInUse({ screen: "in-app", covered: false, locked: false, ...now, ...over }),
    offFront,
    stop: () => (r.stop(), offFront()),
  };
}

/** `visible`, `focused` and whether the open In-app chat is in use, at once. */
const stands = (s) => [s.now.visible, s.now.focused, s.inUse()];

test("IM-2 P2-1: the In-app chat is in use on a phone back in front over a page still hidden, as the hub is told; an Android app before 1.0.4 never is", async () => {
  for (const kind of ["ios", "android"]) {
    const s = shared(kind);
    assert.equal(s.inUse(), true, kind);
    s.see("hidden");
    s.fire.background();
    assert.equal(s.inUse(), false, `${kind}: put away`);
    s.fire.resume({ fromBackground: true });
    assert.deepEqual([s.now, s.inUse()], [{ focused: true, visible: true }, true], `${kind}: back, its page still hidden`);
    assert.equal(s.inUse({ covered: true }), false);
    assert.equal(s.inUse({ locked: true }), false);
    s.fire.background();
    assert.deepEqual([s.now, s.inUse()], [{ focused: false, visible: false }, false], `${kind}: put away again, its page silent`);
    s.stop();
  }
  // Before 1.0.4 Android has no word for being put away: in front as far as anyone knows, so the focus keeps it unread.
  const old = shared("android");
  old.see("hidden");
  old.fire.resume({ fromBackground: true });
  assert.deepEqual([old.now, old.inUse()], [{ focused: false, visible: true }, false]);
  old.see("visible");
  assert.equal(old.inUse(), true, "its page's own word, as ever");
  old.stop();
});

// Between the shell's setup and its listening (`onSettled`) only the foreground signal hears the page and the app: the
// runtime starts from what it says (`isForeground`), so the hub, `focused` and `visible` agree from the first word.

test("IM-2 gap: the shell hands the runtime the foreground signal's word", () => {
  const given = source("shell/BridgeRuntime.tsx").match(/startBridgeRuntime\(\{\n([^]*?)\n {4}\}\);/)?.[1];
  assert.ok(given, "the shell's call is found");
  assert.match(given, /^ {6}isForeground,$/m);
});

test("IM-2 gap: a page shown between the shell's setup and its listening is in use at once", () => {
  for (const kind of ["ios", "android", "web"]) {
    const s = shared(kind, { page: "hidden", gap: (g) => g.see("visible") });
    assert.equal(s.setup, false, `${kind}: as setup reads it`);
    assert.deepEqual(stands(s), [true, true, true], kind);
    assert.deepEqual(s.said.focus, [[true, rt.surfaceOf(kind)]], kind);
    s.see("hidden");
    assert.deepEqual(stands(s), [false, false, false], `${kind}: heard from there on`);
    s.stop();
  }
});

test("IM-2 gap: started over a page still hidden, nothing said meanwhile, the page shown is in use by its own word", () => {
  for (const kind of ["ios", "android", "web"]) {
    const s = shared(kind, { page: "hidden" });
    assert.deepEqual(stands(s), [false, false, false], `${kind}: put away from the start`);
    s.see("visible");
    assert.deepEqual([s.now.focused, s.now.visible, s.inUse()], [true, true, true], kind);
    const own = rt.surfaceOf(kind);
    assert.deepEqual(s.said.focus, [[false, own], [true, own]], kind);
    s.stop();
  }
});

test("IM-2 gap: a phone's app put away meanwhile, its page still saying visible, is never told as in use until it is back", () => {
  for (const kind of ["ios", "android"]) {
    const s = shared(kind, { gap: (g) => g.fire.background() });
    assert.equal(s.setup, true, `${kind}: as setup reads it`);
    assert.deepEqual(stands(s), [false, false, false], kind);
    s.r.refreshFocus();
    assert.deepEqual(s.said.focus, [[false, "mobile"]], `${kind}: its pushes keep coming`);
    s.fire.resume({ fromBackground: true });
    assert.deepEqual(stands(s), [true, true, true], `${kind}: back`);
    assert.deepEqual(s.said.focus, [[false, "mobile"], [true, "mobile"]], kind);
    // Let go with the app: the signal is still heard by main.tsx, `visible` no more.
    s.offFront();
    s.fire.background();
    assert.equal(s.now.visible, true, `${kind}: let go`);
    s.stop();
  }
});

test("IM-2 gap: an iOS app back meanwhile over a page still hidden is in use at once, until it is put away", () => {
  const back = { page: "hidden", gap: (g) => g.fire.resume({ fromBackground: true }) };
  const s = shared("ios", back);
  assert.equal(s.setup, false, "as setup reads it");
  assert.deepEqual(stands(s), [true, true, true]);
  assert.deepEqual(s.said.focus, [[true, "mobile"]]);
  // The shade down and up: away and back, as over any return.
  s.doc.hasFocus = () => false;
  s.win("blur");
  assert.deepEqual(stands(s), [true, false, false], "under the shade");
  s.win("focus");
  assert.deepEqual(stands(s), [true, true, true], "the shade up");
  s.fire.background();
  assert.deepEqual(stands(s), [false, false, false], "put away, its page silent");
  s.r.refreshFocus();
  s.win("focus");
  assert.deepEqual(stands(s), [false, false, false], "and stays away");
  assert.deepEqual(s.said.focus, [[true, "mobile"], [false, "mobile"], [true, "mobile"], [false, "mobile"]]);
  s.offFront();
  s.fire.resume({ fromBackground: true });
  assert.equal(s.now.visible, false, "let go with the app");
  s.stop();
  // Behind the App lock from the start: away until it opens, with no other word.
  let locked = true;
  const l = shared("ios", { ...back, isLocked: () => locked });
  assert.deepEqual([l.now.visible, l.now.focused, l.inUse({ locked })], [true, false, false], "locked");
  locked = false;
  l.r.refreshFocus();
  assert.deepEqual(stands(l), [true, true, true], "opened");
  locked = true;
  l.r.refreshFocus();
  assert.equal(l.now.focused, false, "locked again");
  assert.deepEqual(l.said.focus, [[false, "mobile"], [true, "mobile"], [false, "mobile"]]);
  l.stop();
});

test("focus: iOS started over a page still hidden, with no word of whether it is in front, is not in use until its page or the app says so", () => {
  const says = {
    page: (s) => ((s.doc.visibilityState = "visible"), s.docEvents.get("visibilitychange")()),
    app: (s) => s.fire.resume({ fromBackground: true }),
  };
  for (const [what, back] of Object.entries(says)) {
    const s = standIn("ios");
    s.doc.visibilityState = "hidden";
    assert.equal("isForeground" in s.deps, false, "the word is left out");
    const r = rt.startBridgeRuntime(s.deps);
    assert.equal(r.focused(), false, what);
    r.refreshFocus();
    assert.deepEqual(s.said.focus, [[false, "mobile"]], `${what}: its pushes keep coming`);
    back(s);
    assert.equal(r.focused(), true, `${what}: back`);
    r.stop();
  }
});

test("App lock: iOS started locked over a page shown is not in use, so a word of coming back from under something is a return, never a glance", async () => {
  let locked = true;
  const s = shared("ios", { isLocked: () => locked });
  assert.deepEqual([s.now.visible, s.now.focused], [true, false], "in front, locked");
  await settle();
  const registered = s.said.register.length;
  s.fire.resume({ fromBackground: false });
  await settle();
  assert.equal(s.said.register.length, registered + 1, "a return: the registration is looked at");
  assert.equal(s.now.focused, false, "still locked");
  locked = false;
  s.r.refreshFocus();
  assert.deepEqual(stands(s), [true, true, true], "opened");
  assert.deepEqual(s.said.focus, [[false, "mobile"], [true, "mobile"]]);
  s.stop();
});

test("IM-2 gap: an Android app back meanwhile over a page still hidden waits for its page (before 1.0.4 it never says it is put away)", async () => {
  const s = shared("android", { page: "hidden", gap: (g) => g.fire.resume({ fromBackground: true }) });
  assert.deepEqual(stands(s), [true, false, false]);
  assert.deepEqual(s.said.focus, [[false, "mobile"]]);
  await settle();
  // Not in use, so a word of coming back from under something is a return, never a glance: the registration is looked at.
  const registered = s.said.register.length;
  s.fire.resume({ fromBackground: false });
  await settle();
  assert.equal(s.said.register.length, registered + 1, "a return");
  assert.deepEqual(stands(s), [true, false, false], "its page still hidden");
  s.see("visible");
  assert.deepEqual(stands(s), [true, true, true], "its page's own word");
  assert.deepEqual(s.said.focus, [[false, "mobile"], [true, "mobile"]]);
  s.stop();
  // Left by its page's word alone (`pagehide`): that is not the app saying it is put away, so it is not believed after.
  const p = shared("android", { gap: (g) => g.win("pagehide") });
  assert.deepEqual(stands(p), [false, false, false]);
  p.see("hidden");
  p.fire.resume({ fromBackground: true });
  assert.deepEqual(stands(p), [true, false, false]);
  p.stop();
});

test("focus: the desktop's window alone says its own, whatever the foreground signal says as it starts", async () => {
  for (const front of [true, false]) {
    const s = standIn("desktop");
    s.state.focused = !front;
    const r = rt.startBridgeRuntime({ ...s.deps, isForeground: () => front });
    await settle();
    assert.deepEqual(s.said.focus, [[!front, "desktop"]]);
    r.stop();
  }
});

test("IM-2 P2-1: in a browser the In-app chat is in use by its page alone: hidden, left and restored", async () => {
  const s = shared("web");
  assert.equal(s.inUse(), true);
  s.see("hidden");
  assert.deepEqual(s.now, { focused: false, visible: false });
  s.fire.resume({ fromBackground: true });
  assert.equal(s.inUse(), false, "no app's word counts");
  s.see("visible");
  assert.equal(s.inUse(), true);
  // Left for the back-forward cache and restored.
  s.win("pagehide");
  assert.equal(s.inUse(), false);
  s.win("pageshow", { persisted: true });
  s.win("focus");
  assert.equal(s.inUse(), true);
  s.stop();
});

test("focus: an Android app that never says it is put away (before 1.0.4) is not believed over a hidden page; iOS's says it late", async () => {
  // Put away from there, neither the app nor its page would say so: held in use, its pushes would stop.
  const s = standIn("android");
  const r = rt.startBridgeRuntime(s.deps);
  s.doc.visibilityState = "hidden";
  s.docEvents.get("visibilitychange")();
  s.fire.resume({ fromBackground: true });
  assert.equal(r.focused(), false);
  await s.clock.advance(rt.FOCUS_AGAIN_MS);
  assert.deepEqual(s.said.focus, [[true, "mobile"], [false, "mobile"]]);
  s.doc.visibilityState = "visible";
  s.docEvents.get("visibilitychange")();
  assert.equal(r.focused(), true, "its page's own word, as ever");
  r.stop();
  // iOS before 1.0.4: back within its grace, nothing said it went; put away from there, the grace's end does.
  const i = standIn("ios");
  const q = rt.startBridgeRuntime(i.deps);
  i.doc.visibilityState = "hidden";
  i.docEvents.get("visibilitychange")();
  i.fire.resume({ fromBackground: true });
  assert.equal(q.focused(), true);
  i.fire.background();
  assert.equal(q.focused(), false);
  q.stop();
});

test("focus: started with an Android app in the back already, the first return waits for its page; one after its word is believed", () => {
  const s = standIn("android");
  s.doc.visibilityState = "hidden";
  const r = rt.startBridgeRuntime(s.deps);
  s.fire.resume({ fromBackground: true });
  assert.equal(r.focused(), false, "its `background` came before anyone listened");
  s.fire.background();
  s.fire.resume({ fromBackground: true });
  assert.equal(r.focused(), true);
  r.stop();
});

test("App lock: a phone back over a hidden page is away while locked, a glance there is no return, and in use once it opens", async () => {
  for (const kind of ["ios", "android"]) {
    const s = standIn(kind);
    let locked = false;
    s.deps.isLocked = () => locked;
    const r = rt.startBridgeRuntime(s.deps);
    await settle();
    locked = true;
    backStillHidden(s);
    await settle();
    assert.equal(r.focused(), false, kind);
    assert.deepEqual(s.said.focus, [[true, "mobile"], [false, "mobile"]], `${kind}: never in use behind the lock`);
    // A real return looks at the registration again; a glance does not.
    const registered = s.said.register.length;
    s.fire.resume({ fromBackground: false });
    await settle();
    assert.equal(s.said.register.length, registered, `${kind}: a glance`);
    assert.equal(r.focused(), false, kind);
    locked = false;
    r.refreshFocus();
    assert.equal(r.focused(), true, `${kind}: opened, its page still hidden`);
    assert.deepEqual(s.said.focus.slice(2), [[true, "mobile"]], kind);
    locked = true;
    r.refreshFocus();
    assert.equal(r.focused(), false, `${kind}: locked again`);
    r.stop();
  }
});

test("focus: a browser's hidden page is never in use, whatever says it is back; the desktop's window alone says its own", async () => {
  const w = standIn("web");
  const r = rt.startBridgeRuntime(w.deps);
  backStillHidden(w);
  w.winEvents.get("focus")();
  r.refreshFocus();
  assert.equal(r.focused(), false);
  assert.deepEqual(w.said.focus, [[true, "web"], [false, "web"]]);
  r.stop();
  const d = standIn("desktop");
  const q = rt.startBridgeRuntime(d.deps);
  await settle();
  d.doc.visibilityState = "hidden";
  d.fire.background();
  d.fire.resume({ fromBackground: true });
  q.refreshFocus();
  assert.deepEqual(d.said.focus, [[false, "desktop"]]);
  q.stop();
});

test("links: an ask, thread, discussion or task opens; a share prefills a new thread (never sends); a pairing link goes to the pairing screen", async () => {
  const s = standIn("ios");
  s.state.launch = { kind: "thread", id: "thr_1" };
  s.state.share = { title: "Article", url: "https://example.com/a" };
  rt.startBridgeRuntime(s.deps);
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "thread", id: "thr_1" }]);
  s.fire.link({ kind: "share" });
  await settle();
  assert.deepEqual(s.said.shared, [{ title: "Article", url: "https://example.com/a" }]);
  s.fire.link({ kind: "pair", link: "https://pill.link/pair/abc#k=x&t=y" });
  assert.deepEqual(s.said.paired, ["https://pill.link/pair/abc#k=x&t=y"]);
  assert.equal(s.said.opened.length, 1, "a pairing link opens nothing by itself");
});

test("taps: held to the allow-list again, so a notification never pairs nor takes in a share", async () => {
  const s = standIn("desktop");
  rt.startBridgeRuntime(s.deps);
  for (const l of ["pill://inbox/ask_1", "pill://pair?relay=https://pill.link&hub=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa#k=x&t=y", "pill://share", "javascript:alert(1)", " pill://thread/thr_1"]) s.fire.tap(l);
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }]);
  assert.deepEqual(s.said.paired, []);
  assert.deepEqual(s.said.shared, []);
  assert.equal(rt.tapTarget("pill://share"), null);
  assert.deepEqual(rt.tapTarget("pill://discussion/thr_2?project=prj_1"), { kind: "discussion", id: "thr_2", project: "prj_1" });
});

// ------------------------------------------------------------------ push registration

test("push: a phone registers once wanted and granted, again on a new token or resume, and lets go when no longer wanted", async () => {
  const s = standIn("ios");
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.deepEqual(s.said.register, [{ provider: "apns", environment: "production", device_token: "tok-32-dev_1", push_public_key: "P".repeat(43) }]);
  assert.equal(r.registered(), true);
  // A row changed with nothing to do: no second registration.
  await r.refreshPush();
  assert.equal(s.said.register.length, 1);
  s.fire.token();
  await settle();
  assert.equal(s.said.register.length, 2);
  // Turned off for this device: unregistered on the line and on the device.
  s.state.wanted = false;
  await r.refreshPush();
  assert.equal(s.said.unregister, 1);
  assert.equal(s.said.unregisteredDevice, 1);
  assert.equal(r.registered(), false);
  await r.refreshPush();
  assert.equal(s.said.unregister, 1, "let go once");
});

test("push: never without the OS's permission, a hub id, or on the web and desktop", async () => {
  const denied = standIn("android");
  denied.state.permission = "prompt";
  rt.startBridgeRuntime(denied.deps);
  await settle();
  assert.deepEqual(denied.said.register, []);
  const noIds = standIn("ios");
  noIds.state.ids = null;
  rt.startBridgeRuntime(noIds.deps);
  await settle();
  assert.deepEqual(noIds.said.register, []);
  for (const kind of ["web", "desktop"]) {
    const s = standIn(kind);
    rt.startBridgeRuntime(s.deps);
    await settle();
    assert.deepEqual(s.said.register, [], kind);
  }
});

test("push: nothing registered nor let go until the member's and this device's rows have come", async () => {
  const s = standIn("ios");
  s.state.wanted = null;
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.fire.resume();
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.register, []);
  assert.equal(s.said.unregister, 0);
  // Come, with the master switch off: never registered, so nothing to let go (no churn).
  s.state.wanted = false;
  await r.refreshPush();
  assert.deepEqual(s.said.register, []);
  assert.equal(s.said.unregister + s.said.unregisteredDevice, 0);
  s.state.wanted = true;
  await r.refreshPush();
  assert.equal(s.said.register.length, 1);
});

test("pushWanted: the master switch and this device's override; a device's own push switch off stays registered", () => {
  assert.equal(rt.pushWantedFrom(null, "dev_1"), true, "none kept: on");
  assert.equal(rt.pushWantedFrom({ notification_prefs: { enabled: false } }, "dev_1"), false);
  assert.equal(rt.pushWantedFrom({ notification_prefs: { device_overrides: { dev_1: { enabled: false } } } }, "dev_1"), false);
  assert.equal(rt.pushWantedFrom({ notification_prefs: { device_overrides: { dev_2: { enabled: false } } } }, "dev_1"), true, "another device's override");
  assert.equal(rt.pushWantedFrom({ notification_prefs: { device_overrides: { dev_1: { categories: { agent_pings: false } } } } }, "dev_1"), true);
});

test("push: Push notifications off for this device survives a resume and a catch-up (registered, never let go)", async () => {
  const s = standIn("android");
  const member = { id: "mem_1", notification_prefs: {} };
  const device = { id: "dev_1", push: { provider: "fcm", enabled: false } };
  s.deps.pushWanted = () => rt.pushWantedFrom(member, device.id);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(s.said.register.length, 1);
  s.fire.resume();
  s.fire.caught();
  await settle();
  await r.refreshPush();
  assert.equal(s.said.unregister, 0);
  assert.equal(s.said.unregisteredDevice, 0);
  assert.equal(r.registered(), true);
  // The device's override off: let go.
  member.notification_prefs = { device_overrides: { dev_1: { enabled: false } } };
  await r.refreshPush();
  assert.equal(s.said.unregister, 1);
});

test("push: a change while a registration runs is looked at once it ends, never lost", async () => {
  const s = standIn("ios");
  let open;
  const gate = new Promise((r) => (open = r));
  s.deps.platform.push.permission = async () => (await gate, "granted");
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // Turned off while the first run waits on the OS.
  s.state.wanted = false;
  const again = r.refreshPush();
  open();
  await again;
  await settle();
  assert.equal(s.said.register.length, 1, "the first run finished");
  assert.equal(s.said.unregister, 1, "and the change seen after it");
  assert.equal(r.registered(), false);
});

// ------------------------------------------------------------------ lock-screen answers

const approveAsk = (over = {}) => ({ id: "ask_1", state: "open", parts: [{ id: "p1", spec: { kind: "approve", action: "deploy" } }], ...over });

test("quick answers: sent only for an open, single, unanswered approval the copy has, with yes or no", async () => {
  const s = standIn("ios");
  s.state.asks = {
    ask_1: approveAsk(),
    ask_2: approveAsk({ id: "ask_2", state: "answered" }),
    ask_3: approveAsk({ id: "ask_3", parts: [{ id: "p1", spec: { kind: "approve" } }, { id: "p2", spec: { kind: "approve" } }] }),
    ask_4: approveAsk({ id: "ask_4", parts: [{ id: "p1", spec: { kind: "choice" } }] }),
    ask_5: approveAsk({ id: "ask_5", parts: [{ id: "p1", spec: { kind: "approve" }, answer: { kind: "yes" } }] }),
    ask_6: approveAsk({ id: "ask_6", for_hive: "thr_h" }),
    ask_7: approveAsk({ id: "ask_7", held: { why: "x" } }),
    ask_8: approveAsk({ id: "ask_8" }),
  };
  s.state.answers = [
    { askId: "ask_1", value: "yes", at: 1 },
    { askId: "ask_2", value: "yes", at: 1 },
    { askId: "ask_3", value: "yes", at: 1 },
    { askId: "ask_4", value: "no", at: 1 },
    { askId: "ask_5", value: "no", at: 1 },
    { askId: "ask_6", value: "yes", at: 1 },
    { askId: "ask_7", value: "yes", at: 1 },
    { askId: "ask_8", value: "maybe", at: 1 },
    { askId: "ask_9", value: "yes", at: 1 },
  ];
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 1);
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
  // Not sent, and not given up either while the copy has not caught up since they were taken (ask_9 not in it yet):
  // only "maybe", which no lock screen offers, is gone.
  assert.equal(r.kept(), 7);
  // Caught up: the copy's word is the ask's state. Each answer handed out once.
  s.state.answers = [{ askId: "ask_8", value: "no", at: 2 }];
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.answered.at(-1), ["ask_8", "p1", "no"]);
  assert.equal(r.kept(), 0, "closed, many-part, Hive's, held and unknown asks given up once caught up");
  s.fire.resume();
  await settle();
  assert.equal(s.said.answered.length, 2);
  assert.equal(rt.quickAnswerPart(approveAsk(), { askId: "ask_other", value: "yes", at: 0 }), null, "the ask's own id only");
  assert.equal(rt.quickAnswerPart(null, { askId: "ask_1", value: "yes", at: 0 }), null);
});

test("quick answers: an ask the copy doesn't have yet is kept, then sent once it comes (unknown, known, sent)", async () => {
  const s = standIn("ios");
  s.state.answers = [{ askId: "ask_new", value: "yes", at: 1 }];
  s.state.unknown.add("ask_new");
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.deepEqual(s.said.answered, []);
  assert.equal(r.kept(), 1);
  // Caught up, but the copy still can't say in time: kept.
  s.fire.caught();
  await settle();
  assert.equal(r.kept(), 1);
  // The ask arrives with the next catch-up: sent, once.
  s.state.unknown.delete("ask_new");
  s.state.asks.ask_new = approveAsk({ id: "ask_new" });
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.answered, [["ask_new", "p1", "yes"]]);
  assert.equal(r.kept(), 0);
  s.fire.caught();
  await settle();
  assert.equal(s.said.answered.length, 1);
});

test("quick answers: a resume before the line has caught up never drops an answer; it is tried again and sent", async () => {
  const s = standIn("ios");
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // Approve on the lock screen while the app was away; the copy, still stale, has no such ask yet (`null`).
  s.state.answers = [{ askId: "ask_late", value: "no", at: 5 }];
  s.fire.resume();
  await settle();
  assert.deepEqual(s.said.answered, []);
  assert.equal(r.kept(), 1, "kept, not dropped: nothing caught up since it was taken");
  // The copy catches up a moment later with the line still settling: the retry on the timer sends it.
  s.state.asks.ask_late = approveAsk({ id: "ask_late" });
  await s.clock.advance(rt.ANSWER_RETRY_MS);
  assert.deepEqual(s.said.answered, [["ask_late", "p1", "no"]]);
  assert.equal(r.kept(), 0);
  // One for an ask that is truly gone: given up once a copy caught up since says so.
  s.state.answers = [{ askId: "ask_gone", value: "yes", at: 6 }];
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 1);
  s.fire.caught();
  await settle();
  assert.equal(r.kept(), 0);
  assert.equal(s.said.answered.length, 1);
});

test("quick answers: kept ones are bounded in time and number", async () => {
  const s = standIn("android");
  s.state.answers = Array.from({ length: rt.MOST_KEPT_ANSWERS + 8 }, (_, i) => ({ askId: `ask_${i}`, value: "yes", at: i }));
  for (const a of s.state.answers) s.state.unknown.add(a.askId);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(r.kept(), rt.MOST_KEPT_ANSWERS);
  await s.clock.advance(rt.ANSWER_KEPT_MS);
  await r.drain();
  assert.equal(r.kept(), 0);
  assert.deepEqual(s.said.answered, []);
});

test("quick answers: never for an approval an ask.update rewrote (the lock screen's words may be the older ones)", () => {
  const a = { askId: "ask_1", value: "yes", at: 0 };
  assert.equal(rt.quickAnswerPart(approveAsk({ parts: [{ id: "p1", spec: { kind: "approve" }, updated_rev: 41 }] }), a), null);
  assert.equal(rt.quickAnswerPart(approveAsk({ parts: [{ id: "p1", spec: { kind: "approve" }, updated_rev: "41" }] }), a), null);
  assert.equal(rt.quickAnswerPart(approveAsk({ parts: [{ id: "p1", spec: { kind: "approve" }, updated_rev: 0 }] }), a), "p1");
  assert.equal(rt.quickAnswerPart(approveAsk(), a), "p1");
});

// ------------------------------------------------------------------ replies typed on a notification (IM-3)

/** A device's reply queue: read, not taken; `done` lets go. `answers`: how the hub answers each handed reply. */
function withReplies(s, start = []) {
  const queue = start.slice();
  const typed = listeners();
  const done = [];
  const handed = [];
  const answers = [];
  const refused = [];
  Object.assign(s.deps.platform.push, {
    quickReplies: async () => queue.slice(),
    quickRepliesDone: async (d) => {
      done.push(d);
      for (const id of [...d.sent, ...d.refused]) {
        const at = queue.findIndex((r) => r.clientMsgId === id);
        if (at >= 0) queue.splice(at, 1);
      }
    },
    onQuickReply: typed.on,
  });
  s.deps.reply = (r) => {
    handed.push(r.clientMsgId);
    return new Promise((resolve, reject) => answers.push({ r, resolve, reject }));
  };
  s.deps.onReplyRefused = (reason) => refused.push(reason);
  return { queue, typed, done, handed, answers, refused };
}
const HUB = "a".repeat(32);
const reply = (c, text = "On my way", channel = "In-app", hubId = HUB) => ({ clientMsgId: `qr${c.repeat(32)}`, channel, text, at: 1_000, hubId });

test("IM-3 replies: each handed to the hub once a page, let go of only once the hub has it, a refusal said", async () => {
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.deepEqual(q.handed, [reply("a").clientMsgId]);
  // Typed again, resumed, caught up: never handed twice while its answer is out.
  q.typed.fire();
  s.fire.resume();
  s.fire.caught();
  await settle();
  assert.equal(q.handed.length, 1);
  assert.equal(q.queue.length, 1, "still on the device until the hub has it");
  q.answers.shift().resolve({ ok: true });
  await settle();
  assert.deepEqual(q.done, [{ sent: [reply("a").clientMsgId], refused: [] }]);
  assert.deepEqual(q.queue, []);
  // A new one typed: handed at once; the hub refuses it for good: let go of, and said.
  q.queue.push(reply("b", "x"));
  q.typed.fire();
  await settle();
  assert.deepEqual(q.handed.slice(1), [reply("b").clientMsgId]);
  q.answers.shift().resolve({ ok: false, reason: "In-app is off." });
  await settle();
  assert.deepEqual(q.done.at(-1), { sent: [], refused: [reply("b").clientMsgId] });
  assert.deepEqual(q.refused, ["In-app is off."]);
  // The line went before the hub answered: kept, and handed again on the next drain (the same id: the hub keeps it once).
  q.queue.push(reply("c"));
  assert.equal(await r.drainReplies(), 1);
  q.answers.shift().reject(new Error("the line dropped"));
  await settle();
  assert.equal(q.queue.length, 1);
  assert.equal(await r.drainReplies(), 1);
  assert.deepEqual(q.handed.slice(2), [reply("c").clientMsgId, reply("c").clientMsgId]);
  r.stop();
  q.typed.fire();
  await settle();
  assert.equal(q.handed.length, 4, "stopped: nothing more");
});

test("IM-3 replies: refused for now (or no answer), a reply waits and is handed again a little later, the same id", async () => {
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(q.handed.length, 1);
  // The store failed, the record full, the channel paused: the page rejects, nothing is let go of nor said.
  q.answers.shift().reject(new Error("In-app is paused"));
  await settle();
  assert.deepEqual(q.done, []);
  assert.deepEqual(q.refused, []);
  assert.equal(q.queue.length, 1);
  await s.clock.advance(qr.REPLY_RETRY_MS - 1);
  assert.equal(q.handed.length, 1);
  await s.clock.advance(1);
  assert.deepEqual(q.handed, [reply("a").clientMsgId, reply("a").clientMsgId]);
  // Several failures at once: one retry waits, never one per reply.
  q.answers.shift().reject(new Error("the store failed"));
  q.queue.push(reply("b"));
  assert.equal(await r.drainReplies(), 2, "the one refused for now and the new one");
  q.answers.shift().reject(new Error("full"));
  await settle();
  // The second round in a row that passed nothing: it waits twice as long.
  await s.clock.advance(qr.REPLY_RETRY_MS);
  assert.equal(q.handed.length, 4);
  await s.clock.advance(qr.REPLY_RETRY_MS);
  assert.equal(q.handed.length, 5);
  q.answers.shift().resolve({ ok: true });
  q.answers.shift().resolve({ ok: true });
  await settle();
  assert.deepEqual(q.queue, []);
  // Stopped: no retry fires.
  q.queue.push(reply("c"));
  await r.drainReplies();
  q.answers.shift().reject(new Error("x"));
  await settle();
  r.stop();
  await s.clock.advance(qr.REPLY_RETRY_MS * 2);
  assert.equal(q.handed.length, 6);
});

test("IM-3 replies: refused for now round after round, the wait doubles up to 5 minutes; an answer brings it back to 30 seconds", async () => {
  assert.deepEqual([1, 2, 3, 4, 5, 6, 40].map(qr.replyRetryMs), [30_000, 60_000, 120_000, 240_000, 300_000, 300_000, 300_000]);
  assert.equal(qr.REPLY_RETRY_MOST_MS, 300_000);
  assert.equal(qr.replyRetryMs(0), 30_000);
  assert.equal(qr.replyRetryMs(Number.NaN), 30_000);
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(q.handed.length, 1);
  // The channel paused (or the hub not set up, signed out): each round refused for now, each wait longer.
  for (const wait of [30_000, 60_000, 120_000, 240_000, 300_000, 300_000]) {
    q.answers.shift().reject(new Error("In-app is paused"));
    await settle();
    const before = q.handed.length;
    await s.clock.advance(wait - 1);
    assert.equal(q.handed.length, before, `nothing before ${wait} ms`);
    await s.clock.advance(1);
    assert.equal(q.handed.length, before + 1, `handed again at ${wait} ms`);
  }
  // The hub answers one: the next refusal waits 30 seconds again.
  q.answers.shift().resolve({ ok: true });
  await settle();
  q.queue.push(reply("b"));
  q.typed.fire();
  await settle();
  const before = q.handed.length;
  q.answers.shift().reject(new Error("full"));
  await settle();
  await s.clock.advance(qr.REPLY_RETRY_MS);
  assert.equal(q.handed.length, before + 1);
  r.stop();
});

/** Rounds refused for now until the wait is the longest: the last refusal leaves a 5-minute retry set. */
async function pausedRounds(s, q) {
  for (const wait of [30_000, 60_000, 120_000, 240_000, 300_000]) {
    q.answers.shift().reject(new Error("In-app is paused"));
    await settle();
    await s.clock.advance(wait);
  }
  q.answers.shift().reject(new Error("In-app is paused"));
  await settle();
}

test("IM-3 replies: none waiting (aged out, wiped by a pairing anew), the wait starts over at 30 seconds", async () => {
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  await pausedRounds(s, q);
  const before = q.handed.length;
  // The reply ages out (or the queue is wiped): the read finds none, and the 5-minute retry is let go of.
  q.queue.splice(0);
  assert.equal(await r.drainReplies(), 0);
  // A new reply, refused for now: handed again 30 seconds later, not 5 minutes.
  q.queue.push(reply("b"));
  q.typed.fire();
  await settle();
  assert.equal(q.handed.length, before + 1);
  q.answers.shift().reject(new Error("full"));
  await settle();
  await s.clock.advance(qr.REPLY_RETRY_MS - 1);
  assert.equal(q.handed.length, before + 1);
  await s.clock.advance(1);
  assert.equal(q.handed.length, before + 2, "handed again at 30 seconds");
  r.stop();
});

test("IM-3 replies: a retry that finds none waiting starts the wait over; a read that fails keeps it", async () => {
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  await pausedRounds(s, q);
  // A read that fails says nothing of what waits: the wait stands. The bridges say so with null (the desktop shell or
  // the app's plugin failed, an app too old to answer); one that rejects instead reads the same.
  const read = s.deps.platform.push.quickReplies;
  s.deps.platform.push.quickReplies = async () => null;
  assert.equal(await r.drainReplies(), 0);
  s.deps.platform.push.quickReplies = async () => Promise.reject(new Error("bridge busy"));
  assert.equal(await r.drainReplies(), 0);
  s.deps.platform.push.quickReplies = read;
  let before = q.handed.length;
  await s.clock.advance(qr.REPLY_RETRY_MOST_MS - 1);
  assert.equal(q.handed.length, before);
  await s.clock.advance(1);
  assert.equal(q.handed.length, before + 1, "the 5-minute retry still set after a failed read");
  q.answers.shift().reject(new Error("In-app is paused"));
  await settle();
  // The rounds stand too: refused again, the next wait is still 5 minutes, not 30 seconds.
  await s.clock.advance(qr.REPLY_RETRY_MS);
  assert.equal(q.handed.length, before + 1, "not handed again at 30 seconds after a failed read");
  // The next 5-minute retry fires on a queue the reply aged out of: none waits, so the wait starts over.
  q.queue.splice(0);
  before = q.handed.length;
  await s.clock.advance(qr.REPLY_RETRY_MOST_MS - qr.REPLY_RETRY_MS);
  assert.equal(q.handed.length, before, "the retry found none to hand");
  q.queue.push(reply("b"));
  q.typed.fire();
  await settle();
  q.answers.shift().reject(new Error("full"));
  await settle();
  await s.clock.advance(qr.REPLY_RETRY_MS);
  assert.equal(q.handed.length, before + 2, "handed again at 30 seconds");
  r.stop();
});

test("IM-3 replies: refused for good, the wait starts over at 30 seconds", async () => {
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  await pausedRounds(s, q);
  // The 5-minute retry hands it again; the hub refuses it for good: let go of, said, and the rounds counted from none.
  await s.clock.advance(qr.REPLY_RETRY_MOST_MS);
  q.answers.shift().resolve({ ok: false, reason: "In-app is off." });
  await settle();
  assert.deepEqual(q.refused, ["In-app is off."]);
  assert.deepEqual(q.queue, []);
  q.queue.push(reply("b"));
  q.typed.fire();
  await settle();
  const before = q.handed.length;
  q.answers.shift().reject(new Error("full"));
  await settle();
  await s.clock.advance(qr.REPLY_RETRY_MS - 1);
  assert.equal(q.handed.length, before);
  await s.clock.advance(1);
  assert.equal(q.handed.length, before + 1, "handed again at 30 seconds, not 5 minutes");
  r.stop();
});

test("IM-3 replies: only to the hub each was typed for; none while unpaired", async () => {
  const s = standIn("android");
  const q = withReplies(s, [reply("a", "for B", "In-app", "b".repeat(32)), reply("b")]);
  const asked = [];
  const read = s.deps.platform.push.quickReplies;
  s.deps.platform.push.quickReplies = async (hub) => (asked.push(hub), read(hub));
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // Hub A's alone: a reply typed for hub B (paired before) never goes to A.
  assert.deepEqual(q.handed, [reply("b").clientMsgId]);
  assert.equal(asked[0], HUB);
  // Unpaired: nothing read at all.
  s.state.ids = null;
  q.queue.push(reply("c"));
  assert.equal(await r.drainReplies(), 0);
  // Paired with B now: B's reply goes, A's waiting one does not.
  s.state.ids = { hub: "b".repeat(32), device: "dev_1" };
  assert.equal(await r.drainReplies(), 1);
  assert.deepEqual(q.handed.at(-1), reply("a").clientMsgId);
  assert.equal(asked.at(-1), "b".repeat(32));
});

// ------------------------------------------------------------------ the hub's id for a device paired directly

const RELAY_PAIRED = JSON.stringify({ url: "wss://pill.link/x", mode: "relay", hubId: HUB, device: "dev_1" });
const DIRECT_PAIRED = JSON.stringify({ v: 2, url: "wss://pill.tail/", device: "dev_1" });
/** The workspace's row as the hub keeps it: its id is said whether or not the relay is on. */
const workspaceOf = (hub_id, on = false) => ({ id: "workspace", connection: { relay: { on, ...(hub_id === undefined ? {} : { hub_id }) } } });

test("push ids: the pairing's own hub id first, else the workspace row's, relay on or off", () => {
  const B = "b".repeat(32);
  assert.deepEqual(rt.pushIdsFrom(RELAY_PAIRED, "dev_1", undefined), { hub: HUB, device: "dev_1" }, "pill.link: known at once");
  assert.deepEqual(rt.pushIdsFrom(RELAY_PAIRED, "dev_1", workspaceOf(B)), { hub: HUB, device: "dev_1" }, "the pairing's own first");
  for (const on of [false, true]) assert.deepEqual(rt.pushIdsFrom(DIRECT_PAIRED, "dev_1", workspaceOf(B, on)), { hub: B, device: "dev_1" }, `relay on: ${on}`);
  assert.deepEqual(rt.pushIdsFrom(DIRECT_PAIRED, "dev_1", workspaceOf(` ${B}\n`)), { hub: B, device: "dev_1" }, "trimmed");
  assert.deepEqual(rt.pushIdsFrom(JSON.stringify({ hubId: "  " }), "dev_1", workspaceOf(B)), { hub: B, device: "dev_1" }, "a blank one is none");
});

test("push ids: none with no id said, no device, or no pairing kept, whatever workspace row is still in memory", () => {
  const row = workspaceOf(HUB);
  for (const ws of [undefined, null, {}, { connection: null }, { connection: {} }, { connection: { relay: null } }, workspaceOf(undefined), workspaceOf(null), workspaceOf(""), workspaceOf("  "), workspaceOf(7), workspaceOf("a b"), workspaceOf("h".repeat(129))]) {
    assert.equal(rt.pushIdsFrom(DIRECT_PAIRED, "dev_1", ws), null, JSON.stringify(ws));
    assert.equal(rt.workspaceHubId(ws), null, JSON.stringify(ws));
  }
  assert.equal(rt.pushIdsFrom(DIRECT_PAIRED, "", row), null, "no device");
  for (const held of [null, "", "null", "{", "[]", "7", '"x"']) {
    assert.equal(rt.pushIdsFrom(held, "dev_1", row), null, `signed out or no pairing: ${held}`);
    assert.equal(rt.pushIdsPending(held, undefined), false, `nothing to wait for: ${held}`);
  }
});

test("push ids: waited for only by a pairing without one, until the workspace row comes (null is a copy without it yet)", () => {
  assert.equal(rt.pushIdsPending(DIRECT_PAIRED, undefined), true);
  assert.equal(rt.pushIdsPending(DIRECT_PAIRED, null), true);
  assert.equal(rt.pushIdsPending(DIRECT_PAIRED, workspaceOf(HUB)), false);
  assert.equal(rt.pushIdsPending(DIRECT_PAIRED, workspaceOf(undefined)), false, "come, and it says none");
  assert.equal(rt.pushIdsPending(RELAY_PAIRED, undefined), false);
});

/** The shell's own `pushIds` and `pushWanted` (`shell/pushRegistration.ts`) and its watch of the workspace row (`shell/BridgeRuntime.tsx`), over the pairing and rows here. */
function shellPush(s, { held = DIRECT_PAIRED, rows = {} } = {}) {
  const reads = source("shell/pushRegistration.ts").match(/\n(const workspaceRow = [^]*?\nexport function pushWanted\(\)[^]*?\n\}\n)/)?.[1]?.replace(/^export /gm, "");
  const watch = source("shell/BridgeRuntime.tsx").match(/\n( {4}let offWorkspace = [^]*?\n {4}\}\n)/)?.[1];
  assert.ok(reads && watch, "the shell's lines are found");
  const watched = new Map();
  const at = { held, rows: { "member/mem_1": {}, "device/dev_1": {}, ...rows }, heldReads: 0 };
  const p = {
    // A row is read only while watched; the member's and the device's are here all along.
    row: (kind, key) => (kind !== "workspace" || watched.has(`${kind}/${key}`) ? at.rows[`${kind}/${key}`] : undefined),
    watchRow(kind, key, fn) {
      const place = `${kind}/${key}`;
      watched.set(place, fn);
      if (place in at.rows) fn(at.rows[place]);
      return () => watched.delete(place);
    },
  };
  const js = ts.transpileModule(`${reads}\nfunction follow(platform, p, runtime) {\n${watch}\nreturn () => offWorkspace();\n}`, { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } }).outputText;
  const names = { the: () => p, heldHub: () => (at.heldReads++, at.held), selfDevice: () => "dev_1", status: () => ({ member: "mem_1" }), mobileKind: (k) => k === "ios" || k === "android", pushIdsFrom: rt.pushIdsFrom, pushIdsPending: rt.pushIdsPending, pushWantedFrom: rt.pushWantedFrom };
  const shell = new Function(...Object.keys(names), `${js}\nreturn { pushIds, pushWanted, follow };`)(...Object.values(names));
  Object.assign(s.deps, { ids: shell.pushIds, pushWanted: shell.pushWanted });
  const r = rt.startBridgeRuntime(s.deps);
  const off = shell.follow(s.deps.platform, p, r);
  return {
    r,
    at,
    off,
    shell,
    watching: () => watched.has("workspace/workspace"),
    /** The workspace row as the copy says it now (null: not held yet). */
    async come(row) {
      at.rows["workspace/workspace"] = row;
      watched.get("workspace/workspace")?.(row);
      await settle();
    },
  };
}

test("push: a phone paired directly registers once the workspace row says the hub's id, once, and never lets go meanwhile", async () => {
  for (const kind of ["ios", "android"]) {
    const s = standIn(kind);
    const asked = [];
    const register = s.deps.platform.push.register;
    s.deps.platform.push.register = (hub, device) => (asked.push([hub, device]), register(hub, device));
    const sh = shellPush(s);
    await settle();
    s.fire.resume();
    s.fire.caught();
    await sh.come(null);
    assert.deepEqual([asked, s.said.unregister, s.said.unregisteredDevice], [[], 0, 0], `${kind}: nothing on a guess`);
    await sh.come(workspaceOf(HUB));
    assert.deepEqual(asked, [[HUB, "dev_1"]], kind);
    assert.equal(s.said.register.length, 1);
    assert.equal(sh.r.registered(), true);
    // The row changes otherwise, or the copy loses it a moment (loaded anew): it stands as it is.
    await sh.come({ ...workspaceOf(HUB, true), name: "Home" });
    await sh.come(undefined);
    await sh.come(null);
    await sh.come(workspaceOf(HUB));
    assert.equal(asked.length, 1, `${kind}: registered once`);
    assert.deepEqual([s.said.unregister, s.said.unregisteredDevice, sh.r.registered()], [0, 0, true], `${kind}: never let go`);
    // Turned off while the row is away: let go of, with no hub's id needed to.
    await sh.come(null);
    sh.at.rows["member/mem_1"] = { notification_prefs: { enabled: false } };
    await sh.r.refreshPush();
    assert.deepEqual([s.said.unregister, s.said.unregisteredDevice], [1, 1], `${kind}: off`);
  }
});

test("push: signed out, a device paired directly is let go of though the workspace row is still in memory", async () => {
  const s = standIn("ios");
  const sh = shellPush(s, { rows: { "workspace/workspace": workspaceOf(HUB) } });
  await settle();
  assert.equal(s.said.register.length, 1);
  sh.at.held = null;
  await sh.r.refreshPush();
  assert.deepEqual([s.said.unregister, s.said.unregisteredDevice, sh.r.registered()], [1, 1, false]);
  await sh.come(workspaceOf(HUB));
  assert.equal(s.said.register.length, 1, "nor registered again by the row");
});

test("the phone's one offer waits for the hub's id: a workspace row still coming, or one that says none, offers nothing", async () => {
  const s = standIn("ios");
  const sh = shellPush(s);
  const may = () => offer.mayOffer({ settled: () => true, guideDecided: () => true, onboarding: () => false, wanted: sh.shell.pushWanted, registers: () => sh.shell.pushIds() !== null });
  await settle();
  assert.deepEqual([sh.shell.pushWanted(), may()], [null, false], "not come yet");
  await sh.come(workspaceOf(undefined));
  assert.deepEqual([sh.shell.pushWanted(), may()], [true, false], "come, and it says none");
  await sh.come(workspaceOf(HUB));
  assert.equal(may(), true);
  sh.at.rows["member/mem_1"] = { notification_prefs: { enabled: false } };
  assert.equal(may(), false, "notifications off");
});

test("push: a pill.link pairing registers with its own id at once, the workspace row not come", async () => {
  const s = standIn("ios");
  shellPush(s, { held: RELAY_PAIRED });
  await settle();
  assert.equal(s.said.register.length, 1);
});

test("IM-3 replies: a device paired directly hands them on as the workspace row says the hub's id, read again only for another", async () => {
  const s = standIn("ios");
  const q = withReplies(s, [reply("a")]);
  let reads = 0;
  const read = s.deps.platform.push.quickReplies;
  s.deps.platform.push.quickReplies = (hub) => (reads++, read(hub));
  const sh = shellPush(s);
  await settle();
  assert.deepEqual([reads, q.handed], [0, []], "no hub known: none read");
  await sh.come(workspaceOf(HUB));
  assert.deepEqual([reads, q.handed], [1, [reply("a").clientMsgId]]);
  await sh.come({ ...workspaceOf(HUB), name: "Home" });
  assert.equal(reads, 1, "the same hub: not read again");
});

test("push: the shell watches the workspace row only where a hub's id is used, and lets it go with the screen", async () => {
  // Reading the kept pairing takes it as this screen's (`heldHub`): never in a browser tab.
  const web = shellPush(standIn("web"), { rows: { "workspace/workspace": workspaceOf(HUB) } });
  await settle();
  assert.deepEqual([web.watching(), web.at.heldReads], [false, 0]);
  const desk = standIn("desktop");
  withReplies(desk);
  const sh = shellPush(desk, { rows: { "workspace/workspace": workspaceOf(HUB) } });
  await settle();
  assert.equal(sh.watching(), true);
  assert.deepEqual(desk.said.register, [], "a desktop registers for no pushes");
  sh.off();
  assert.equal(sh.watching(), false);
  assert.match(source("shell/BridgeRuntime.tsx"), /return \(\) => \{\s*rt = null;[^]*?\n {6}offWorkspace\(\);\n/, "let go with the runtime");
});

test("IM-3 replies: a refusal for good is told apart from one that may pass; the chat is read up to the hub's time", () => {
  for (const why of ["invalid", "not_found", "not_allowed", "members_only", "id_reused", "too_large"]) assert.equal(qr.replyRefusedForGood(why), true, why);
  for (const why of ["failed", "full", "conflict", "signed_out", "expect", undefined, null, 7]) assert.equal(qr.replyRefusedForGood(why), false, String(why));
  const HOUR = 3_600_000;
  const sent = (at) => ({ kind: "channel_in_app_sent", at });
  // Sent hours after it was typed (the App lock, offline): read up to when it was typed, never to when it went.
  assert.equal(qr.replyReadAt(1_000_000, sent(1_000_000 + 3 * HOUR), false, 1_000_000 + 3 * HOUR), 1_000_000);
  // A device clock 5 s behind the hub's, sent at once: the typed time on the hub's clock.
  assert.equal(qr.replyReadAt(1_000_000, sent(1_005_200), false, 1_000_200), 1_005_000);
  // A device clock ahead of the hub's: brought back onto the hub's clock, never past when the hub took it.
  assert.equal(qr.replyReadAt(1_000_000, sent(990_100), false, 1_000_100), 990_000);
  assert.equal(qr.replyReadAt(1_000_500, sent(1_000_000), false, 1_000_000), 1_000_000);
  // A replayed answer (its `at` the first send's), or none: the typed time as it is.
  assert.equal(qr.replyReadAt(1_000_000, sent(1_000_000 + 3 * HOUR), true, 1_000_000 + 5 * HOUR), 1_000_000);
  assert.equal(qr.replyReadAt(1_000.7, null, false, 2_000), 1_001);
  assert.equal(qr.replyReadAt(1_000, { at: "5000" }, false, 2_000), 1_000);
  assert.equal(qr.replyReadAt(1_000, sent(-1), false, 2_000), 1_000);
  assert.equal(qr.replyReadAt(1_000, sent(Number.NaN), false, 2_000), 1_000);
  // Never negative.
  assert.equal(qr.replyReadAt(-5, {}, false, 0), 0);
  assert.equal(qr.replyReadAt(100, sent(50), false, 10_000), 0);
});

test("IM-3 replies: none read behind the App lock; read once it opens", async () => {
  const s = standIn("android");
  const q = withReplies(s, [reply("a")]);
  let locked = true;
  s.deps.isLocked = () => locked;
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  q.typed.fire();
  await settle();
  assert.deepEqual(q.handed, []);
  locked = false;
  assert.equal(await r.drainReplies(), 1);
  assert.deepEqual(q.handed, [reply("a").clientMsgId]);
});

test("IM-3 replies: a device or app with no reply reads none (an older shell, no hub hand-off)", async () => {
  const s = standIn("ios");
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(await r.drainReplies(), 0);
  const t = standIn("ios");
  const q = withReplies(t, [reply("a")]);
  delete t.deps.reply;
  const r2 = rt.startBridgeRuntime(t.deps);
  await settle();
  assert.equal(await r2.drainReplies(), 0);
  assert.equal(q.queue.length, 1);
});

test("IM-3 desktop: the assistant's In-app message shows with its reply field and its sound level, the body as the hub said it", async () => {
  const s = standIn("desktop");
  withReplies(s);
  rt.startBridgeRuntime(s.deps);
  await settle();
  const quick = { channel: "In-app", reply_label: "Reply", placeholder: "Message Robin" };
  s.fire.notify({ v: 1, id: "ntf_1", kind: "in_app_assistant", title: "Robin", body: "New message", deep_link: "pill://thread/thr_a", collapse_id: "in_app:thr_a", badge: 2, sound: "subtle", quick_reply: quick });
  assert.deepEqual(s.said.shown.at(-1), { title: "Robin", body: "New message", deepLink: "pill://thread/thr_a", tag: "in_app:thr_a", id: "ntf_1", sound: "subtle", badge: 2, quickReply: quick, hubId: HUB });
  // A reply field only on the assistant's message, and only on a channel a reply may name; labels fall back.
  s.fire.notify({ v: 1, id: "ntf_2", kind: "thread_done", title: "Done", quick_reply: quick });
  assert.equal(s.said.shown.at(-1).quickReply, undefined);
  s.fire.notify({ v: 1, id: "ntf_3", kind: "in_app_assistant", title: "Robin", quick_reply: { channel: "In-app\n" } });
  assert.equal(s.said.shown.at(-1).quickReply, undefined);
  s.fire.notify({ v: 1, id: "ntf_4", kind: "in_app_assistant", title: "Robin", quick_reply: { channel: "In-app", reply_label: "", placeholder: 7 } });
  assert.deepEqual(s.said.shown.at(-1).quickReply, { channel: "In-app", reply_label: "Reply", placeholder: "Message" });
  // A sound the device does not know plays its own (none said).
  s.fire.notify({ v: 1, id: "ntf_5", kind: "in_app_assistant", title: "Robin", sound: "loud" });
  assert.equal(s.said.shown.at(-1).sound, undefined);
  // In front: nothing from the OS (the hub keeps quiet for a chat on screen, and the page says it).
  s.fire.focus(true);
  s.fire.notify({ v: 1, id: "ntf_6", kind: "in_app_assistant", title: "Robin", quick_reply: quick });
  assert.equal(s.said.shown.at(-1).id, "ntf_5");
  // Unpaired: no reply field (a reply typed there would go to whichever hub is paired next).
  s.fire.focus(false);
  s.state.ids = null;
  s.fire.notify({ v: 1, id: "ntf_8", kind: "in_app_assistant", title: "Robin", quick_reply: quick });
  assert.equal(s.said.shown.at(-1).id, "ntf_8");
  assert.equal(s.said.shown.at(-1).quickReply, undefined);
  assert.equal(s.said.shown.at(-1).hubId, undefined);
  // A shell with no reply field: none offered.
  const old = standIn("desktop");
  rt.startBridgeRuntime(old.deps);
  await settle();
  old.fire.notify({ v: 1, id: "ntf_7", kind: "in_app_assistant", title: "Robin", quick_reply: quick });
  assert.equal(old.said.shown.at(-1).quickReply, undefined);
});

test("a browser's notification never reads the pairing: a tab left behind never forgets the one another tab made since", async () => {
  const link = await load("shell/link");
  const kept = new Map();
  const store = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v), removeItem: (k) => void kept.delete(k) };
  const pairing = (token, device) => JSON.stringify({ url: "wss://pill.link/x", mode: "relay", hubId: HUB, device, token });
  const s = standIn("web");
  s.doc.hasFocus = () => false;
  s.deps.reply = async () => ({ ok: true });
  // As the shell's `ids()` reads it: through `heldHub`, which remembers the pairing as this screen's.
  let reads = 0;
  s.deps.ids = () => (reads++, rt.pushIdsFrom(link.heldHub(store), "dev_1"));
  store.setItem(link.HUB_KEY, pairing("tok-old", "dev_1"));
  link.heldHub(store);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // Another tab pairs anew; a message with a reply field then comes to this one, not in front.
  const newer = pairing("tok-new", "dev_2");
  store.setItem(link.HUB_KEY, newer);
  s.fire.notify({ v: 1, id: "ntf_1", kind: "in_app_assistant", title: "Robin", body: "New message", quick_reply: { channel: "In-app", reply_label: "Reply", placeholder: "Message" } });
  assert.deepEqual(s.said.shown, [{ title: "Robin", body: "New message", id: "ntf_1" }], "shown, with no reply field");
  // Signing out of this tab leaves the other's pairing.
  assert.equal(link.forgetHub(store), false);
  assert.equal(store.getItem(link.HUB_KEY), newer, "the other tab's pairing is still kept");
  assert.equal(reads, 0);
  r.stop();
});

test("IM-3 soundOf and replyOf: the device asked for none or subtle, else its own; a reply field only where one may be", () => {
  assert.equal(rt.soundOf("none"), "none");
  assert.equal(rt.soundOf("subtle"), "subtle");
  assert.equal(rt.soundOf("default"), undefined);
  assert.equal(rt.soundOf("Subtle"), undefined);
  assert.equal(rt.soundOf(undefined), undefined);
  assert.equal(rt.replyOf({ kind: "in_app_assistant", quick_reply: null }), undefined);
  assert.equal(rt.replyOf({ kind: "in_app_assistant", quick_reply: { channel: " " } }), undefined);
  assert.deepEqual(rt.replyOf({ kind: "in_app_assistant", quick_reply: { channel: "In-app", reply_label: "R".repeat(65), placeholder: "P".repeat(128) } }), { channel: "In-app", reply_label: "Reply", placeholder: "P".repeat(128) });
});

// ------------------------------------------------------------------ App lock

/** The App lock over a stand-in biometric: each prompt waits until `answer` settles it. */
function lockStandIn(over = {}) {
  const clock = fakeClock();
  const prompts = { busy: 0, endedAt: Number.NEGATIVE_INFINITY };
  const seen = { prompts: 0, states: [] };
  let pending = [];
  const store = new Map([["pill.appLock", "1"]]);
  const deps = {
    on: () => store.get("pill.appLock") === "1",
    secure: async () => true,
    authenticate: () => (seen.prompts++, new Promise((r) => pending.push(r))),
    changed: (st) => seen.states.push(st),
    now: clock.now,
    prompts,
    ...over,
  };
  const lock = rt.createAppLock(deps);
  const answer = async (ok) => {
    const p = pending;
    pending = [];
    for (const r of p) r(ok);
    await settle();
  };
  return { lock, clock, prompts, seen, store, answer, deps };
}

test("App lock: fails closed: locked before anything is drawn, the owner asked at once, whatever the biometric says", async () => {
  const t = lockStandIn();
  assert.equal(t.lock.state().locked, true, "locked as it is made");
  t.lock.start();
  await settle();
  assert.equal(t.seen.prompts, 1);
  await t.answer(true);
  assert.equal(t.lock.state().locked, false);
  // Locked out of Face ID (the biometric reads "none") still asks: the passcode is behind it.
  const out = lockStandIn();
  out.lock.start();
  await settle();
  assert.equal(out.seen.prompts, 1);
  await out.answer(false);
  assert.deepEqual(out.lock.state(), { locked: true, failed: true, busy: false });
  // A device that can't say whether it is secure: asked all the same.
  const unsure = lockStandIn({ secure: async () => Promise.reject(new Error("x")) });
  unsure.lock.start();
  await settle();
  assert.equal(unsure.seen.prompts, 1);
  // Only a device with no way to prove its owner at all opens with no prompt.
  const bare = lockStandIn({ secure: async () => false });
  bare.lock.start();
  await settle();
  assert.equal(bare.seen.prompts, 0);
  assert.equal(bare.lock.state().locked, false);
  // Off: never locked.
  const off = lockStandIn();
  off.store.clear();
  const offLock = rt.createAppLock(off.deps);
  assert.equal(offLock.state().locked, false);
  offLock.background();
  assert.equal(offLock.state().locked, false);
});

test("App lock: the prompt's own resume never locks again nor prompts again (no Face ID loop)", async () => {
  const t = lockStandIn();
  t.lock.start();
  await settle();
  // iOS: the sheet makes the app inactive, then active again; a resume lands while the prompt is up and right after.
  t.lock.front();
  t.lock.background();
  await t.answer(true);
  t.lock.front();
  t.lock.background();
  t.lock.front();
  await settle();
  assert.equal(t.seen.prompts, 1, "one prompt");
  assert.equal(t.lock.state().locked, false, "not locked again");
  // Control Center, a permission sheet: a resume with no time in the back asks nothing.
  await t.clock.advance(60_000);
  t.lock.front();
  await settle();
  assert.equal(t.seen.prompts, 1);
  assert.equal(t.lock.state().locked, false);
});

test("App lock: locks going to the back, asks once coming back; a failed prompt waits for Try again, never loops", async () => {
  const t = lockStandIn();
  t.lock.start();
  await settle();
  await t.answer(true);
  await t.clock.advance(60_000);
  t.lock.background();
  assert.equal(t.lock.state().locked, true, "locked in the back");
  assert.equal(t.seen.prompts, 1, "no prompt while away");
  t.lock.front();
  t.lock.front();
  await settle();
  assert.equal(t.seen.prompts, 2, "asked once on coming back");
  await t.answer(false);
  assert.deepEqual(t.lock.state(), { locked: true, failed: true, busy: false });
  // The failed sheet's own resume: no new prompt.
  t.lock.front();
  await t.clock.advance(60_000);
  t.lock.front();
  await settle();
  assert.equal(t.seen.prompts, 2);
  // Try again, pressed twice: one prompt.
  const a = t.lock.unlock();
  const b = t.lock.unlock();
  assert.equal(a, b);
  await settle();
  assert.equal(t.seen.prompts, 3);
  assert.equal(t.lock.state().busy, true);
  await t.answer(true);
  assert.equal(await a, true);
  assert.equal(t.lock.state().locked, false);
});

test("App lock: put away as the device alone says it, its page hidden all along, it locks, and the next return asks", async () => {
  const t = lockStandIn();
  const doc = Object.assign(new EventTarget(), { visibilityState: "visible" });
  const win = new EventTarget();
  const [resumes, backgrounds] = [new Set(), new Set()];
  const on = (set) => (fn) => (set.add(fn), () => set.delete(fn));
  const say = (set) => [...set].forEach((fn) => fn());
  const off = rt.followAppLock(t.lock, { doc, win, platform: { onResume: on(resumes), onBackground: on(backgrounds) } });
  t.lock.start();
  await settle();
  await t.answer(true);
  await t.clock.advance(60_000);
  // Hidden: locked. Back as the app says it, its page still hidden: asked, and opened.
  doc.visibilityState = "hidden";
  doc.dispatchEvent(new Event("visibilitychange"));
  assert.equal(t.lock.state().locked, true);
  say(resumes);
  await settle();
  assert.equal(t.seen.prompts, 2);
  // The sheet itself may put the app in the back a moment: it locks nothing.
  say(backgrounds);
  await t.answer(true);
  say(backgrounds);
  assert.equal(t.lock.state().locked, false, "the prompt's own coming and going");
  await t.clock.advance(60_000);
  // Put away again: the page has nothing new to say.
  say(backgrounds);
  assert.equal(t.lock.state().locked, true, "locked at once");
  say(backgrounds);
  assert.equal(t.seen.prompts, 2, "no prompt while away");
  say(resumes);
  await settle();
  assert.equal(t.seen.prompts, 3, "asked as it comes back");
  await t.answer(true);
  await t.clock.advance(60_000);
  // Let go: nothing locks it any more.
  off();
  assert.deepEqual([resumes.size, backgrounds.size], [0, 0]);
  doc.dispatchEvent(new Event("visibilitychange"));
  win.dispatchEvent(new Event("pagehide"));
  assert.equal(t.lock.state().locked, false);
  assert.match(source("shell/BridgeRuntime.tsx"), /\n {6}offLock\(\);\n/, "the app lets its own go with the screen");
});

test("App lock: Settings' own prompt (turning the lock on) never locks the app as its sheet comes and goes", async () => {
  const t = lockStandIn();
  t.lock.start();
  await settle();
  await t.answer(true);
  await t.clock.advance(60_000);
  let done;
  const p = rt.promptOwner(() => new Promise((r) => (done = r)), "Turn on App lock", t.clock.now, t.prompts);
  t.lock.background();
  assert.equal(t.lock.state().locked, false, "the sheet's doing");
  done(true);
  assert.equal(await p, true);
  t.lock.background();
  assert.equal(t.lock.state().locked, false, "just after it, too");
  await t.clock.advance(rt.PROMPT_GRACE_MS);
  t.lock.background();
  assert.equal(t.lock.state().locked, true);
  assert.equal(await rt.promptOwner(async () => Promise.reject(new Error("x")), "x", t.clock.now, t.prompts), false);
  assert.equal(t.prompts.busy, 0);
});

test("App lock: a locked screen is away to the hub and says no ping over the lock; opening it says in use again", async () => {
  const s = standIn("ios");
  let locked = true;
  s.deps.isLocked = () => locked;
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // Visible and focused under the lock: still away, so the hub keeps sending pushes.
  assert.deepEqual(s.said.focus, [[false, "mobile"]]);
  assert.equal(r.focused(), false);
  s.docEvents.get("visibilitychange")();
  s.winEvents.get("focus")();
  assert.deepEqual(s.said.focus, [[false, "mobile"]], "a tap on the lock never says in use");
  s.fire.notify({ v: 1, id: "n", kind: "agent_ping", title: "Ping", body: "secret words" });
  assert.deepEqual(s.said.toasts, [], "nothing said over the lock");
  // Every 10 minutes: nothing said for a locked screen.
  await s.clock.advance(rt.FOCUS_AGAIN_MS);
  assert.deepEqual(s.said.focus, [[false, "mobile"]]);
  // Opened: in use at once, and a ping is said again.
  locked = false;
  r.refreshFocus();
  assert.deepEqual(s.said.focus.at(-1), [true, "mobile"]);
  s.fire.notify({ v: 1, id: "n2", kind: "agent_ping", title: "Ping" });
  assert.deepEqual(s.said.toasts, [["Ping"]]);
  // Locked again with the screen still up: away at once, and the next ping is not said.
  locked = true;
  r.refreshFocus();
  assert.deepEqual(s.said.focus.at(-1), [false, "mobile"]);
  s.fire.notify({ v: 1, id: "n3", kind: "agent_ping", title: "Ping 3" });
  assert.equal(s.said.toasts.length, 1);
});

test("App lock: lock-screen answers wait behind the lock, untaken, and are sent once it opens", async () => {
  const s = standIn("android");
  let locked = true;
  s.deps.isLocked = () => locked;
  s.state.asks.ask_1 = approveAsk();
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.fire.resume();
  s.fire.caught();
  await settle();
  assert.equal(await r.drain(), 0);
  assert.deepEqual(s.said.answered, [], "nothing sent behind the lock");
  assert.equal(s.state.answers.length, 1, "left on the device, not taken");
  locked = false;
  assert.equal(await r.drain(), 1);
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
  assert.equal(s.state.answers.length, 0);
});

test("quick answers: stopped, no retry timer is left behind", async () => {
  const s = standIn("ios");
  s.state.answers = [{ askId: "ask_x", value: "yes", at: 1 }];
  s.state.unknown.add("ask_x");
  const r = rt.startBridgeRuntime(s.deps);
  r.stop();
  await settle();
  assert.equal(r.kept(), 1);
  assert.equal(s.clock.timers.size, 0);
});

test("App lock: kept on this device alone, named by the biometric, none without one", () => {
  const store = new Map();
  const ls = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, v), removeItem: (k) => store.delete(k) };
  assert.equal(rt.appLockOn(ls), false);
  rt.setAppLock(ls, true);
  assert.equal(store.get("pill.appLock"), "1");
  assert.equal(rt.appLockOn(ls), true);
  rt.setAppLock(ls, false);
  assert.equal(rt.appLockOn(ls), false);
  assert.equal(rt.appLockOn(null), false);
  assert.equal(rt.biometricName("face", "ios"), "Face ID");
  assert.equal(rt.biometricName("touch", "ios"), "Touch ID");
  assert.equal(rt.biometricName("fingerprint", "android"), "Biometrics");
  assert.equal(rt.biometricName("none", "ios"), null);
});

test("IM-2 focus: the assistant's chat on screen is told as the in-app surface at once while in use, this device's own again after", async () => {
  assert.equal(rt.IN_APP_SURFACE, "in-app");
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/notifications.rs"), "utf8");
  assert.match(rust, /pub const IN_APP_SURFACE: &str = "in-app";/, "the hub's own word");
  const page = source("shell/BridgeRuntime.tsx");
  assert.match(page, /const chatScreen = \(\) => \(\{ screen: place\(\)\.screen\.kind, covered: phone\(\) && drawer\(\), locked: lockState\(\)\.locked, focused: focused\(\), visible: visible\(\) \}\);/);
  assert.match(page, /const chatShown = \(\) => chatOnScreen\(chatScreen\(\)\);/);
  assert.match(page, /createEffect\(chatShown, \(on\) => rt\?\.showing\(on \? IN_APP_SURFACE : null\)\);/);
  // IM-2 P2-1: the chat reads only while in use, the same truth the hub is told with the focus.
  assert.match(page, /\(\) => chatInUse\(chatScreen\(\)\),\s*\(on\) => void setInAppInUse\(on\),/);
  assert.match(page, /onFocus: setFocused,/);
  assert.match(page, /createSignal\(isForeground\(\), \{ ownedWrite: true \}\);/);
  assert.match(page, /const offFront = onForegroundEvent\(\(e\) => void setVisible\(e\.kind !== "background"\)\);/, "in front as every screen reads it, never the page's word alone");
  assert.match(page, /return \(\) => \{\s*rt = null;[\s\S]*?offFront\(\);/, "let go with the runtime");
  assert.match(page, /runtime\.showing\(chatShown\(\) \? IN_APP_SURFACE : null\);/, "said as it starts too");
  const src = source("platform/bridgeRuntime.ts");
  assert.match(src, /showing\(on: string \| null\) \{\s*const next = on \|\| own;\s*if \(next === surface\) return;\s*surface = next;[^}]*if \(said === true\) line\.sendFocus\(true, surface\);/);
  // The OS badge where it counts the assistant's messages alone, from the synced count.
  // M-1: never a 0 for not knowing yet, nor while In-app is off.
  assert.match(page, /inAppIsOn\(\) && unreadKnown\(\) && badgeSourceFor\(prefsOf\(me\(\)\), selfDevice\(\)\) === "assistant_only" \? unread\(\) : null/);
});

// ------------------------------------------------------------------ the Settings model

test("prefs: every default read from a member row with none, and the record's choices as kept", () => {
  const p = model.prefsOf({ id: "m" }, "Asia/Dubai");
  assert.equal(p.enabled, true);
  assert.equal(p.suppressElsewhere, true);
  assert.equal(p.categories.task_done, false, "Tasks done is off unless turned on");
  // The owner's five on, every other off.
  assert.deepEqual(model.CATEGORY_KEYS.filter((k) => p.categories[k]), ["in_app_assistant", "inbox_asks_blocking", "inbox_notices", "thread_done", "discussion_done", "agent_pings"]);
  assert.deepEqual(model.CATEGORY_KEYS.filter((k) => !p.categories[k]), ["inbox_asks_nonblocking", "agent_activity", "task_done", "updates"]);
  assert.deepEqual(p.quiet, { enabled: false, start: 1320, end: 420, timezone: "Asia/Dubai", allowBlocking: false, allowAssistant: false });
  assert.deepEqual([p.badgeSource, p.preview, p.sound, p.sounds], ["inbox_and_assistant", "full", "default", {}]);
  const q = model.prefsOf({ notification_prefs: { enabled: false, categories: { thread_done: false, nope: true }, quiet_hours: { enabled: true, start_minute: 60, end_minute: 120, timezone: "Europe/Tallinn", allow_blocking_asks: true }, device_overrides: { dev_1: { enabled: false } }, project_overrides: { prj_1: { categories: { agent_pings: false } } } } });
  assert.equal(q.enabled, false);
  assert.equal(q.categories.thread_done, false);
  assert.equal("nope" in q.categories, false);
  assert.deepEqual(q.quiet, { enabled: true, start: 60, end: 120, timezone: "Europe/Tallinn", allowBlocking: true, allowAssistant: false });
  assert.deepEqual(q.devices, { dev_1: { enabled: false, categories: {} } });
  assert.deepEqual(q.projects, { prj_1: { categories: { agent_pings: false } } });
});

test("categories: one per record category, Discussions done the member's own and Agent activity apart, its words plain", () => {
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/notifications.rs"), "utf8");
  const body = rust.slice(rust.indexOf("pub fn as_str(self)"), rust.indexOf("pub fn on_by_default(self)"));
  const keys = [...body.matchAll(/=> "([a-z_]+)"/g)].map((m) => m[1]);
  assert.deepEqual([...model.CATEGORY_KEYS].sort(), [...keys].sort(), "the same ten as the record");
  // Each default as the record's `on_by_default`.
  const onBlock = rust.slice(rust.indexOf("pub fn on_by_default(self)"), rust.indexOf("pub fn kind(self)"));
  const onArm = onBlock.slice(0, onBlock.indexOf("=> true"));
  for (const c of model.CATEGORIES) {
    const variant = c.key.split("_").map((w) => (w === "nonblocking" ? "NonBlocking" : w[0].toUpperCase() + w.slice(1))).join("");
    assert.equal(onArm.includes(`NotificationCategory::${variant}`), c.on, c.key);
  }
  const by = Object.fromEntries(model.CATEGORIES.map((c) => [c.key, c]));
  assert.equal(by.discussion_done.name, "Discussions done");
  assert.doesNotMatch(by.discussion_done.line, /Hive/, "the member's own discussions, never Hive's");
  assert.equal(by.agent_activity.name, "Agent activity");
  assert.equal(by.agent_activity.on, false);
  assert.ok(model.CATEGORY_KEYS.indexOf("agent_activity") === model.CATEGORY_KEYS.indexOf("discussion_done") + 1, "listed beside Discussions done");
  // Turned on globally, kept: a project or device with no choice of its own follows it.
  const q = model.prefsOf({ notification_prefs: { categories: { agent_activity: true }, project_overrides: { prj_1: { categories: { agent_activity: false } } } } });
  assert.equal(q.categories.agent_activity, true);
  assert.deepEqual(q.projects.prj_1.categories, { agent_activity: false });
  assert.equal(model.overrideSays(q.devices.dev_1), "", "a device with no choice follows the member's");
});

test("quiet hours: off is enabled false with the hours beside it, never start == end; on with no span is refused", () => {
  const off = model.quietPatch({ enabled: false, start: 1320, end: 420, timezone: "Asia/Dubai", allowBlocking: false, allowAssistant: false });
  assert.deepEqual(off, { quiet_hours: { enabled: false, start_minute: 1320, end_minute: 420, timezone: "Asia/Dubai", allow_blocking_asks: false, allow_in_app_assistant: false } });
  assert.equal(model.quietPatch({ enabled: true, start: 1320, end: 420, timezone: "", allowBlocking: false, allowAssistant: true }).quiet_hours.allow_in_app_assistant, true, "the assistant let through is sent whole with the rest");
  assert.notEqual(off.quiet_hours.start_minute, off.quiet_hours.end_minute);
  assert.equal(model.quietPatch({ enabled: true, start: 600, end: 600, timezone: "", allowBlocking: false }), null);
  // Off with the same minute twice is still off, said as off.
  assert.equal(model.quietPatch({ enabled: false, start: 600, end: 600, timezone: "", allowBlocking: false }).quiet_hours.enabled, false);
  assert.equal(model.quietPatch({ enabled: true, start: 2000, end: -5, timezone: "", allowBlocking: false }).quiet_hours.start_minute, 1439);
  assert.equal(model.minuteWords(1320), "22:00");
  assert.equal(model.minuteOptions(615).filter((o) => o.value === "615").length, 1, "a saved minute off the half hours kept");
});

test("overrides: one field changed at a time, the whole override sent, none left lets it go", () => {
  const o = model.withOverride(undefined, null, false);
  assert.deepEqual(model.overridePatch("device_overrides", "dev_1", o), { device_overrides: { dev_1: { enabled: false } } });
  const o2 = model.withOverride(o, "agent_pings", true);
  assert.deepEqual(model.overridePatch("device_overrides", "dev_1", o2), { device_overrides: { dev_1: { enabled: false, categories: { agent_pings: true } } } });
  const o3 = model.withOverride(model.withOverride(o2, null, undefined), "agent_pings", undefined);
  assert.deepEqual(model.overridePatch("project_overrides", "prj_1", o3), { project_overrides: { prj_1: null } });
  assert.equal(model.triOf, undefined, "no three ways left in the model");
  assert.equal(model.fromTri, undefined);
});

test("words: the area's summary, a device's, the OS permission and a push registration (never a token)", () => {
  const p = model.prefsOf({});
  assert.equal(model.notificationsSays(p), "On");
  assert.equal(model.notificationsSays({ ...p, enabled: false }), "Off");
  assert.equal(model.notificationsSays({ ...p, quiet: { ...p.quiet, enabled: true } }), "Quiet hours");
  assert.equal(model.notificationsSays({ ...p, shared: Object.fromEntries(model.CATEGORY_KEYS.map((k) => [k, false])) }), "Paused");
  assert.equal(model.notificationsSays({ ...p, channels: { push: { enabled: false, categories: {} }, in_app: { enabled: false, categories: {} } } }), "Paused", "both ways off");
  assert.equal(model.notificationsSays({ ...p, channels: { push: { enabled: false, categories: {} }, in_app: { categories: {} } } }), "On", "in-app still on");
  assert.equal(model.overrideSays(undefined), "");
  assert.equal(model.overrideSays({ enabled: false, categories: {} }), "Off");
  assert.equal(model.overrideSays({ categories: { task_done: true } }), "Custom");
  assert.deepEqual(["granted", "denied", "prompt"].map(model.permissionWords), ["Allowed", "Blocked", "Not set"]);
  assert.equal(model.pushWords(null), "Not registered");
  assert.equal(model.pushWords({ provider: "apns", enabled: false }), "Off");
  assert.equal(model.pushWords({ provider: "fcm", push_key_id: "0123456789abcdef" }), "Registered");
});

test("IM-2 model: badge, lock screen and sounds read tolerantly; a device's override sent whole with every choice it keeps", () => {
  const p = model.prefsOf({ notification_prefs: { badge_source: "assistant_only", preview_privacy: "private", sound: "subtle", category_sounds: { in_app_assistant: "silent", nope: "subtle", thread_done: "loud" }, quiet_hours: { start_minute: 1, end_minute: 2, allow_in_app_assistant: true }, device_overrides: { d1: { badge_source: "inbox_only", preview_privacy: "nope", sound: "silent", category_sounds: { in_app_assistant: "subtle" } } }, project_overrides: { p1: { categories: { in_app_assistant: false, task_done: true } } } } });
  assert.deepEqual([p.badgeSource, p.preview, p.sound, p.sounds], ["assistant_only", "private", "subtle", { in_app_assistant: "silent" }]);
  assert.equal(p.quiet.allowAssistant, true);
  assert.deepEqual(p.devices.d1, { categories: {}, badgeSource: "inbox_only", sound: "silent", sounds: { in_app_assistant: "subtle" } }, "a value a later release keeps reads as none chosen");
  assert.deepEqual(p.projects.p1, { categories: { task_done: true } }, "a project never chooses Home's own In-app assistant");
  // A later release's values read as the defaults.
  const later = model.prefsOf({ notification_prefs: { badge_source: "everything", preview_privacy: "blurred", sound: "chime" } });
  assert.deepEqual([later.badgeSource, later.preview, later.sound], ["inbox_and_assistant", "full", "default"]);
  // A category switched on a device keeps the device's badge, lock screen and sounds (the record takes it whole).
  const next = model.withOverride(p.devices.d1, "thread_done", false);
  assert.deepEqual(model.overridePatch("device_overrides", "d1", next), { device_overrides: { d1: { categories: { thread_done: false }, badge_source: "inbox_only", sound: "silent", category_sounds: { in_app_assistant: "subtle" } } } });
  const less = model.withDeviceSound(model.withDeviceChoice(model.withDeviceChoice(next, "badgeSource", undefined), "sound", undefined), "in_app_assistant", undefined);
  assert.deepEqual(model.overridePatch("device_overrides", "d1", model.withOverride(less, "thread_done", undefined)), { device_overrides: { d1: null } }, "nothing left lets it go");
  // A project's patch: its switches alone, never Home's own category nor a device's choices.
  assert.deepEqual(model.overridePatch("project_overrides", "p1", { categories: { in_app_assistant: true, task_done: true }, badgeSource: "assistant_only" }), { project_overrides: { p1: { categories: { task_done: true } } } });
  assert.deepEqual(model.PROJECT_CATEGORY_KEYS.includes("in_app_assistant"), false);
  // The member's own sound for a category: Default lets it go.
  assert.deepEqual(model.categorySoundPatch("in_app_assistant", "default"), { category_sounds: { in_app_assistant: null } });
  assert.deepEqual(model.categorySoundPatch("in_app_assistant", "subtle"), { category_sounds: { in_app_assistant: "subtle" } });
  // M-2: the member's own sound lets the category's go; Standard is kept when the member's is another.
  assert.deepEqual(model.categorySoundPatch("in_app_assistant", "default", "subtle"), { category_sounds: { in_app_assistant: "default" } }, "Standard sticks over a Subtle member sound");
  assert.deepEqual(model.categorySoundPatch("in_app_assistant", "subtle", "subtle"), { category_sounds: { in_app_assistant: null } });
  assert.equal(model.soundOf(model.prefsOf({ notification_prefs: { sound: "subtle", category_sounds: { in_app_assistant: "default" } } }), "in_app_assistant"), "default", "and reads back as Standard");
  assert.equal(model.soundOf(p, "in_app_assistant"), "silent");
  assert.equal(model.soundOf(p, "thread_done"), "subtle", "else the member's own sound");
});

test("IM-2 presets: Standard, Messaging mode and Quiet as the hub's DevicePreset::choices, known again from a device's choices", () => {
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/notifications.rs"), "utf8");
  const choices = rust.slice(rust.indexOf("pub fn choices(self)"), rust.indexOf("impl MemberSetNotificationPrefs"));
  assert.match(choices, /DevicePreset::Default => None/);
  assert.match(choices, /DevicePreset::Messaging => Some\(OverrideChoices \{\s*enabled: Some\(true\),\s*categories: only\(&\[NotificationCategory::InAppAssistant\]\),\s*badge_source: Some\(BadgeSource::AssistantOnly\),/);
  assert.match(choices, /DevicePreset::Quiet => Some\(OverrideChoices \{\s*categories: only\(&\[NotificationCategory::InboxAsksBlocking, NotificationCategory::InAppAssistant\]\),\s*sound: Some\(NotificationSound::Subtle\),/);
  const all = (on) => Object.fromEntries(model.CATEGORY_KEYS.map((k) => [k, on.includes(k)]));
  assert.deepEqual(model.presetPatch("d1", "messaging"), { device_overrides: { d1: { enabled: true, categories: all(["in_app_assistant"]), badge_source: "assistant_only" } } });
  assert.deepEqual(model.presetPatch("d1", "quiet"), { device_overrides: { d1: { categories: all(["inbox_asks_blocking", "in_app_assistant"]), sound: "subtle" } } });
  assert.deepEqual(model.presetPatch("d1", "default"), { device_overrides: { d1: null } });
  assert.deepEqual(model.PRESETS.map((o) => o.name), ["Standard", "Messaging mode", "Quiet", "Off"], "never a bare Default (layout-lint's copy floor)");
  assert.match(choices, /DevicePreset::Off => Some\(OverrideChoices \{ enabled: Some\(false\), \.\.OverrideChoices::default\(\) \}\)/);
  assert.deepEqual(model.presetPatch("d1", "off"), { device_overrides: { d1: { enabled: false } } });
  // Known again, as the hub keeps them.
  const kept = (preset) => model.prefsOf({ notification_prefs: model.presetPatch("d1", preset) }).devices.d1;
  assert.equal(model.presetOf(undefined), "default");
  assert.equal(model.presetOf(kept("messaging")), "messaging");
  assert.equal(model.presetOf(kept("quiet")), "quiet");
  assert.equal(model.presetOf(kept("off")), "off");
  assert.equal(model.overrideSays(kept("off")), "Off");
  // The hub keeps categories in its own order: the same choices still are the preset.
  const hubOrder = { ...kept("messaging"), categories: Object.fromEntries(Object.entries(kept("messaging").categories).reverse()) };
  assert.equal(model.presetOf(hubOrder), "messaging");
  assert.equal(model.overrideSays(kept("messaging")), "Messaging mode");
  assert.equal(model.overrideSays(kept("quiet")), "Quiet");
  // One switch changed after: its own (Custom).
  const changed = model.withOverride(kept("messaging"), "thread_done", true);
  assert.equal(model.presetOf(changed), null);
  assert.equal(model.overrideSays(changed), "Custom");
  assert.equal(model.overrideSays({ categories: {}, badgeSource: "inbox_only" }), "Custom");
  assert.equal(model.overrideSays({ enabled: true, categories: {} }), "On");
  // Off is Off whatever else it keeps (categories chosen before it was switched off), as its row on the list says.
  const offWith = { enabled: false, categories: { thread_done: true }, sound: "subtle" };
  assert.equal(model.presetOf(offWith), "off");
  assert.equal(model.overrideSays(offWith), "Off");
});

test("updates: the in-app alerts on by default and apart from the push, off by default; a device's to choose, never a project's", () => {
  const p = model.prefsOf({});
  assert.deepEqual([p.updatesInApp, p.categories.updates], [true, false]);
  assert.equal(model.prefsOf({ notification_prefs: { updates_in_app: false } }).updatesInApp, false);
  assert.equal(model.PROJECT_CATEGORY_KEYS.includes("updates"), false);
  assert.deepEqual(model.overridePatch("project_overrides", "p1", { categories: { updates: true, task_done: true } }), { project_overrides: { p1: { categories: { task_done: true } } } });
  assert.deepEqual(model.overridePatch("device_overrides", "d1", { categories: { updates: true } }), { device_overrides: { d1: { categories: { updates: true } } } });
});

test("updates: a preset never names them to a hub from before them, and one picked before them is still that preset while they are off", () => {
  for (const preset of ["messaging", "quiet"]) {
    const now = model.presetPatch("d1", preset).device_overrides.d1;
    const before = model.presetPatch("d1", preset, false).device_overrides.d1;
    assert.equal(now.categories.updates, false);
    assert.equal("updates" in before.categories, false, "that hub would refuse the whole patch");
    assert.deepEqual({ ...before.categories, updates: false }, now.categories);
    const kept = model.prefsOf({ notification_prefs: { device_overrides: { d1: before } } }).devices.d1;
    assert.equal(model.presetOf(kept), preset);
    assert.equal(model.presetOf(kept, true), null, "the member turned them on: that device is sent them, so it is no such preset");
    assert.equal(model.overrideSays(kept, true), "Custom");
  }
  // The page draws and sends them only where the hub says it takes them.
  const page = source("settings/Notifications.tsx");
  assert.match(page, /const updatesOffered = \(\): boolean => hasFeature\("update_controls_v2"\);/);
  assert.match(page, /<Show when=\{updatesOffered\(\)\}>\s*<LSection name=\{PILL_UPDATES\} class="nt-list">/);
  assert.equal(model.CATEGORIES.find((c) => c.key === model.UPDATES).name, "Pill updates");
  assert.doesNotMatch(page, /New releases/);
  assert.match(page, /name="In-app alerts"[^>]*checked=\{prefs\(\)\.updatesInApp\} disabled=\{!me\(\)\}/, "apart from the master switch");
  assert.match(page, /presetPatch\(props\.id, p, updatesOffered\(\)\)/);
});

test("IM-2 badge: each device's own source, else the member's; the count as the hub's BadgeSource::badge", () => {
  const p = model.prefsOf({ notification_prefs: { badge_source: "inbox_only", device_overrides: { d1: { badge_source: "assistant_only" } } } });
  assert.equal(model.badgeSourceFor(p, "d1"), "assistant_only");
  assert.equal(model.badgeSourceFor(p, "d2"), "inbox_only");
  assert.equal(model.badgeSourceFor(p, null), "inbox_only");
  assert.deepEqual(["inbox_and_assistant", "assistant_only", "inbox_only"].map((s) => model.badgeOf(s, 3, 4)), [7, 4, 3]);
  assert.deepEqual(model.BADGE_SOURCES.map((o) => o.value), ["inbox_and_assistant", "assistant_only", "inbox_only"]);
  assert.deepEqual(model.PREVIEWS.map((o) => o.name), ["Full", "Private"]);
  assert.deepEqual(model.SOUNDS.map((o) => o.name), ["Standard", "Subtle", "Silent"]);
});

test("IM-2 page: In-app assistant's sound under its switch, Badge count, Lock-screen previews, the assistant through quiet hours, a device's presets; never a project's In-app override", () => {
  const page = source("settings/Notifications.tsx");
  assert.match(page, /<Show when=\{c\.key === ASSISTANT && ch\(\) === "push" && categoryOnFor\(prefs\(\), null, null, "push", c\.key\)\}>\s*<LChoice seg name=\{assistantSoundName\(assistant\(\)\)\}/);
  assert.match(page, /<LChoice name="Badge count" value=\{prefs\(\)\.badgeSource\} options=\{badgeSources\(assistant\(\)\)\}/);
  assert.match(page, /<LChoice seg name="Lock-screen previews" value=\{prefs\(\)\.preview\} options=\{PREVIEWS\}/);
  assert.match(page, /<LSwitch name=\{assistantThroughName\(assistant\(\)\)\} checked=\{quiet\(\)\.allowAssistant\}/);
  assert.match(page, /<Presets id=\{props\.id\} over=\{over\(\)\} memberUpdates=\{updatesPushed\(prefs\(\)\)\} legacyOff=\{apart\(\) && legacyOff\(\)\} disabled=\{!ready\(\)\} \/>/);
  assert.match(page, /<For each=\{PROJECT_CATEGORIES\}>/, "a project's page never offers Home's own");
  assert.match(page, /aria-pressed=\{now\(\) === o\.value \? "true" : "false"\}/);
  // M-2: the member's sound passed, so Standard sticks when it is another. M-3: a device's Assistant sound shows while
  // the assistant notifies it, by its own choice or by the member's.
  assert.match(page, /categorySoundPatch\(ASSISTANT, v as Sound, prefs\(\)\.sound\)/);
  assert.match(page, /<Show when=\{ch\(\) === "push" && c\.key === ASSISTANT && categoryOnFor\(prefs\(\), props\.id, null, "push", c\.key\)\}>/);
  // Structured rows and chips: no prose status sentence on the page.
  for (const prose of [/Used by/, /Not used yet/, /is on\b/, /is off\b/]) assert.doesNotMatch(page, prose, String(prose));
});

test("IM-2 owner's note: the assistant is its own name on every IM-2 label (the default and a custom one) and in Settings search", () => {
  for (const name of ["Pill-E", "Jarvis"]) {
    const row = model.categoriesFor(name).find((c) => c.key === "in_app_assistant");
    assert.deepEqual([row.name, row.line], [name, `${name} texts you in Pill.`], name);
    assert.equal(model.assistantSoundName(name), `${name} sound`);
    assert.deepEqual(model.badgeSources(name).map((o) => o.name), [`Inbox + ${name}`, `${name} only`, "Inbox only"]);
    assert.deepEqual(model.badgeSources(name).map((o) => o.value), ["inbox_and_assistant", "assistant_only", "inbox_only"], "the record's values never change");
    assert.equal(model.assistantThroughName(name), `Let ${name} messages through`);
    // Every other category keeps its own words, in the same order.
    assert.deepEqual(model.categoriesFor(name).filter((c) => c.key !== "in_app_assistant"), model.CATEGORIES.filter((c) => c.key !== "in_app_assistant"));
  }
  assert.equal(model.PROJECT_CATEGORIES.some((c) => c.key === "in_app_assistant"), false, "never a project's");
  const page = source("settings/Notifications.tsx");
  // As Home's In-app card names it: the workspace's assistant_name, else the app's default (Pill-E).
  assert.match(page, /const assistantNameOf = \(ws: Row \| null \| undefined\): string => str\(ws\?\.assistant_name\)\.trim\(\) \|\| ASSISTANT_NAME;/);
  assert.match(page, /const assistant = \(\) => assistantNameOf\(m\.workspace\(\)\);/);
  assert.match(page, /const listed = \(\) => categoriesFor\(assistant\(\)\)\.filter\(\(c\) => c\.key !== UPDATES\);/);
  assert.equal(page.match(/<For each=\{listed\(\)\}>/g)?.length, 2, "the page's list and a device's");
  assert.match(page, /value=\{over\(\)\?\.badgeSource \?\? prefs\(\)\.badgeSource\}\s*options=\{badgeSources\(assistant\(\)\)\}/);
  assert.match(page, /name=\{assistantSoundName\(assistant\(\)\)\}/);
  // Settings search finds it by its name and by "assistant".
  assert.match(page, /assistant: assistantNameOf\(ws\(\)\[0\]\)/);
  assert.match(page, /categoriesHere\(lookNow\(\)\.assistant\)\.map\(\(c\) => \(\{ name: c\.name, path: \[\], words: c\.key === ASSISTANT \? `notify assistant \$\{c\.name\} messages \$\{c\.line\}` : `notify \$\{c\.line\}` \}\)\)/);
  assert.doesNotMatch(page, /"Assistant sound"|"Let assistant messages through"|"Inbox \+ Assistant"/, "no fixed Assistant label left");
  assert.match(readFileSync(resolve(SRC, "ui.tsx"), "utf8"), /export const ASSISTANT_NAME = "Pill-E";/, "the default the labels fall back to");
});

// ------------------------------------------------------------------ the page's sources

test("Settings, Notifications: registered after General, its three addresses, the ledger's flat rows alone", () => {
  const settings = source("settings/Settings.tsx");
  assert.ok(settings.indexOf(`{ id: "general", name: "General", group: "Workspace" }`) < settings.indexOf(`{ id: "notifications", name: "Notifications", group: "Workspace" }`));
  assert.ok(settings.indexOf(`{ id: "notifications", name: "Notifications", group: "Workspace" }`) < settings.indexOf(`{ id: "models", name: "Models", group: "Workspace" }`));
  assert.match(settings, /notifications: \{ Area: \(p\) => <NotificationsArea path=\{p\.path\} go=\{p\.go\} \/>, title: notificationsTitle, index: notificationsIndex, says: notificationsSaysNow/);
  assert.doesNotMatch(source("settings/tabs.ts"), /Notifications/, "the legacy SYSTEM_TABS are left alone");
  const page = source("settings/Notifications.tsx");
  for (const legacy of [/class="sec\b/, /class="pls\b/, /<table/, /\bclass="dt"/, /·/]) assert.doesNotMatch(page, legacy, String(legacy));
  // No raw category key nor id in what is shown: names come from CATEGORIES.
  assert.doesNotMatch(page, />\s*(inbox_|thread_done|agent_pings|agent_activity|discussion_done|in_app_assistant)/);
  const m = source("settings/notificationsModel.ts");
  for (const c of ["In-app assistant", "Asks that hold up work", "Other asks", "Notices", "Threads done", "Discussions done", "Agent activity", "Tasks done", "Agent pings"]) assert.ok(m.includes(`get name() { return "${c}"; }`), c);
  assert.doesNotMatch(m, /·/);
  // Quiet hours always sent whole, off included.
  assert.match(page, /quietPatch\(\{ \.\.\.quiet\(\), \.\.\.change \}\)/);
});

test("Project settings: Can notify you and Allow agent pings go to project.set_notifications; the overrides row opens its page", () => {
  const p = source("settings/ProjectParts.tsx");
  assert.match(p, /save\("project\.set_notifications", \{ project: id\(\), can_notify: on \}\)/);
  assert.match(p, /save\("project\.set_notifications", \{ project: id\(\), agent_pings_enabled: on \}\)/);
  assert.match(p, /Your notification overrides/);
  assert.match(p, /go\(settingsAt\("notifications", "projects", id\(\)\)\)/);
  assert.doesNotMatch(p, /project\.set_notices/);
});

test("Notifications pages: the member's own devices only; no Clear on this device; a project that can't notify shows no overrides", () => {
  const page = source("settings/Notifications.tsx");
  assert.match(page, /function ownDevices\(devices: Row\[\]\): Row\[\] \{\n  const me = status\(\)\?\.member;\n  if \(!me\) return \[\];/);
  assert.match(page, /sortDevices\(ownDevices\(devices\(\)\), self\(\), activityKept\(\)\)/);
  assert.match(page, /ownDevices\(devices\(\)\)\.find\(\(d\) => d\.id === props\.id\)/);
  assert.doesNotMatch(page, /members\(\)\[0\]/, "never another member's row");
  assert.match(page, /<Show when=\{push\(\)\?\.provider && !isSelf\(\)\}>/);
  assert.match(page, /name=\{isSelf\(\) \? "On this device" : `On \$\{str\(device\(\)\?\.name\) \|\| "this device"\}`\}/);
  assert.match(page, /const canNotify = \(\) => projectCanNotify\(project\(\)\);/);
  assert.match(page, /<Show\n\s+when=\{canNotify\(\)\}\n\s+fallback=/);
  assert.match(page, /This project can't notify you\. Questions still appear in your Inbox\./);
  assert.match(page, /Clear saved overrides/);
  assert.doesNotMatch(page, /Reset to default|Reset saved overrides/, "no default to go back to");
  assert.match(source("settings/ProjectParts.tsx"), /const canNotify = \(\) => projectCanNotify\(props\.project\);/);
});

test("App lock: drawn beside the app's frame (never under the first sync's inert gate), the frame out of reach while locked", () => {
  const app = source("App.tsx");
  assert.match(app, /inert=\{sync\(\)\.gate \|\| appLocked\(\) \? true : undefined\}/);
  assert.match(app, /aria-hidden=\{sync\(\)\.gate \|\| appLocked\(\) \? "true" : undefined\}/);
  // After the frame closes, inside `.bd`: the lock is the frame's sibling, with only the capsules' `.cft-top` between.
  assert.match(app, /\n( +)<\/div>\n\1\{\/\*(?:(?!\*\/)[^])*\*\/\}\n(?:\1<div class="cft-top"[^\n]*>\n(?:\1 +[^\n]*\n)*\1<\/div>\n)?\1<BridgeRuntime side=\{side\} onPeek=\{[^}]*\} \/>\n +<\/div>\n +<\/ModelContext>/);
  // What stands beside the frame is out of reach with it, and an outcome shipped is not said behind the lock, nor kept to be
  // said as it opens (in a real browser: capsules-live.test.mjs).
  assert.match(app, /<div class="cft-top" data-mode=\{mode\(\)\} inert=\{appLocked\(\) \? true : undefined\} aria-hidden=\{appLocked\(\) \? "true" : undefined\}>/);
  const ship = source("craft/ShipLayer.tsx");
  assert.match(ship, /export function playShip\(s: Ship\): void \{\n\s+if \(appLocked\(\)\) return;/);
  assert.match(ship, /createEffect\(appLocked, \(on\) => void \(on && drop\(\)\)\);/);
  assert.match(ship, /<Show when=\{!appLocked\(\) && now\(\)\} keyed>/);
  const runtime = source("shell/BridgeRuntime.tsx");
  // In the frame's own Dark or Light (`.pd` tokens), never `.scr`: its scoped `position:relative` would push the lock
  // below the fold.
  assert.match(runtime, /class="pd alk" data-mode=\{mode\(\)\}/);
  assert.doesNotMatch(runtime, /class="scr[^"]*alk/);
  assert.match(readFileSync(resolve(SRC, "design/app-lock.css"), "utf8"), /\.alk \.alk-go\{[^}]*background:var\(--button\);color:var\(--on-button\)\}/, "Unlock filled, outside .scr too");
  assert.match(runtime, /\{t\("shell\.lock\.failed"\)\}/);
  assert.equal(SHELL_WORDS["lock.failed"], "Couldn't verify it's you. Try again.");
  assert.doesNotMatch(runtime, /Not unlocked/);
  assert.match(runtime, /const offLock = followAppLock\(lock, \{ doc: document, win: window, platform \}\);/, "locked and asked again by the page's word and the app's");
  assert.doesNotMatch(runtime, /platform\.onResume\(\(\) => \{\s*lock\(\)/, "never locked on resume");
  assert.match(source("settings/Settings.tsx"), /promptOwner\(\(r\) => platform\.biometrics\.authenticate\(r\), "Turn on App lock"\)/);
  // Locking takes a toast down and tells the hub; opening tells it again and sends the answers held behind the lock.
  assert.match(runtime, /if \(s\.locked\) dismissToast\(\);\n\s+rt\?\.refreshFocus\(\);\n\s+if \(!s\.locked\) void rt\?\.drain\(\);/);
  assert.match(runtime, /isLocked: \(\) => lock\.state\(\)\.locked/);
  assert.doesNotMatch(runtime, /app switcher/);
  assert.doesNotMatch(source("platform/bridgeRuntime.ts"), /app switcher/);
});

test("App lock: a lock already on keeps its Settings row with no biometric left, so it can be turned off", () => {
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /<Show when=\{kind\(\) \|\| on\(\)\}>\n\s+<LSwitch name="App lock" line=\{appLockLine\(kind\(\)\)\}/);
  assert.match(settings, /if \(!kind\) return "Unlock Pill with your passcode";/);
  const kotlin = readFileSync(resolve(SRC, "../../../mobile/android/app/src/main/java/dev/pill/app/PillNativePlugin.kt"), "utf8");
  assert.match(kotlin, /val authenticators = BIOMETRIC_WEAK or DEVICE_CREDENTIAL\n/, "the device credential on every Android version");
  assert.match(kotlin, /act\.supportFragmentManager\.isStateSaved\) \{\n\s+finish\(false\)/);
});

test("sign-in: a scan the camera can't run says why; a cancel says nothing", () => {
  const signIn = source("home/SignIn.tsx");
  assert.match(signIn, /return noScan\(e instanceof QrScanError \? e\.reason : "error"\);/);
  assert.match(signIn, /const noScan = \(why: QrScanFault\) => \{[^}]*setScanWhy\(scanFaultWords\(why\)\);\n  \};/);
  assert.match(signIn, /\/\/ Cancelled: nothing to say\.\n\s+if \(text === null\) return;/);
  // iOS says `UNAVAILABLE` of two things, told apart by their words (`qrFault`): only a missing camera takes Scan off the page.
  const swift = readFileSync(resolve(SRC, "../../../mobile/ios/PillNativePlugin/PillNativePlugin.swift"), "utf8");
  const scan = swift.slice(swift.indexOf("@objc func qrScan("), swift.indexOf("// MARK: - Haptics"));
  assert.deepEqual([...scan.matchAll(/call\.reject\("([^"]+)", "UNAVAILABLE"\)/g)].map((m) => m[1]), ["This device has no camera", "No view to present from"]);
  assert.match(source("platform/native.ts"), /const NO_VIEW = "No view to present from";/);
});

test("connect-only: Scan QR code pairs through the pairing screen, never by itself; the app never runs a node", () => {
  const signIn = asEnglish(source("home/SignIn.tsx"));
  assert.match(signIn, /Scan QR code/);
  assert.match(signIn, /props\.onLink\(got\.link, got\.at\)/, "a scanned link goes to Pairing and RelayConfirm");
  assert.doesNotMatch(signIn, /pairWith\([^)]*scan/i);
  const main = source("main.tsx");
  assert.match(main, /if \(got\) pairAnew\(got\.link, got\.at\)/);
  for (const f of ["home/SignIn.tsx", "shell/BridgeRuntime.tsx", "settings/Notifications.tsx"]) assert.doesNotMatch(source(f), /pill-node|install a node/i, f);
  const runtime = source("shell/BridgeRuntime.tsx");
  // Wave N6: a share lands where it asked (the Assistant, a project; Home when it named none), always as a draft.
  assert.match(runtime, /placeWhenKnown\(s\.destination, destinationReads, \(to\) => \{\n\s+handOff\(to, shareDraft\(s\), s\.files \?\? \[\]\);/, "a share is a draft, where it asked once that is known");
  assert.match(runtime, /if \(words\.trim\(\) && !giveSharedWords\(to, words\)\) keepDraft\(key, appendDraft\(draftOf\(key\), words\)\);/, "added to a draft, never over it");
  assert.doesNotMatch(runtime, /send\("thread\.(create|send)"/, "a share is never sent by itself");
});

test("N4: an ask said in front is held back where it is already on screen: the Inbox, or the thread that asked it", () => {
  const ask = { kind: "inbox", id: "ask_1" };
  assert.equal(rt.askSaidHere(ask, { kind: "needs" }, "thr_1"), false, "the Inbox list or an ask in it");
  assert.equal(rt.askSaidHere(ask, { kind: "thread", id: "thr_1" }, "thr_1"), false, "the thread that asked it");
  assert.equal(rt.askSaidHere(ask, { kind: "thread", id: "thr_2" }, "thr_1"), true, "another thread");
  assert.equal(rt.askSaidHere(ask, { kind: "files" }, "thr_1"), true, "anywhere else");
  assert.equal(rt.askSaidHere(ask, { kind: "thread", id: "thr_1" }, null), true, "an ask the copy does not hold yet: said");
  assert.equal(rt.askSaidHere({ kind: "thread", id: "thr_1" }, { kind: "needs" }, null), true, "not an ask: always said");
  assert.equal(rt.askSaidHere(undefined, { kind: "needs" }, null), true, "no link: said");
  const src = readFileSync(resolve(SRC, "shell/BridgeRuntime.tsx"), "utf8");
  assert.match(src, /if \(!askSaidHere\(target, at, ask \? str\(ask\.thread\) \|\| null : null\)\) return;/, "the toast asks it first");
  // One said elsewhere goes once the member reaches its ask: it would cover the Inbox's own controls.
  assert.match(src, /createEffect\(\s*\(\) => place\(\)\.screen,\s*\(screen\) => dropShownAsks\(screen\),\s*\);/);
  assert.match(src, /if \(id\) \{\s*shownAsks\.set\(`push-ask-\$\{id\}`, \{ target: target!, thread: null \}\);/, "one not in the copy yet is tracked too");
  // It is an ask all the same: its own icon (never the tick of something done), Answer, and its words under its title.
  assert.match(src, /toast\(\{ id: `push-ask-\$\{id\}`, icon: "i-ask", text, subtitle: body, heard, actions: \[\{ label: t\("common\.answer"\), primary: true,/);
  assert.match(src, /else if \(!askSaidHere\(a\.target, screen, a\.thread\)\) \{\s*shownAsks\.delete\(id\);\s*dismissToast\(id\);/);
});

// ------------------------------------------------------------------ lock-screen answers to an ask that pins a file (N2)

test("quick answers (N2): an ask that pins a file is never answered from the lock screen; its ask opens in the Inbox", async () => {
  const s = standIn("ios");
  const checked = [];
  const told = [];
  s.state.asks = { ask_1: approveAsk(), ask_p: approveAsk({ id: "ask_p" }) };
  s.deps.askHasPins = async (id) => (checked.push(id), id === "ask_p");
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.state.answers = [
    { askId: "ask_p", value: "yes", at: 1 },
    { askId: "ask_1", value: "no", at: 1 },
  ];
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 1);
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "no"]], "only the ask with no pinned file is answered");
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_p" }]);
  assert.deepEqual(told, ["ask_p"]);
  assert.equal(r.kept(), 0, "given up, never tried again forever");
  s.fire.caught();
  await settle();
  assert.equal(s.said.answered.length, 1);
  assert.deepEqual(told, ["ask_p"]);
  assert.deepEqual(checked.sort(), ["ask_1", "ask_p"], "checked only once the ask is one a lock screen may answer");
});

test("quick answers (N2): when the hub can't say (undefined, a throw, a rejection), nothing is sent and the answer is kept", async () => {
  for (const say of [async () => undefined, async () => { throw new Error("offline"); }, () => { throw new Error("sync throw"); }, async () => null]) {
    const s = standIn("ios");
    s.state.asks = { ask_1: approveAsk() };
    s.deps.askHasPins = say;
    let told = 0;
    s.deps.onPinnedQuickAnswer = () => told++;
    s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
    const r = rt.startBridgeRuntime(s.deps);
    assert.equal(await r.drain(), 0);
    assert.deepEqual(s.said.answered, [], "fails closed: never sent on a guess");
    assert.deepEqual(s.said.opened, []);
    assert.equal(told, 0);
    assert.equal(r.kept(), 1, "kept and tried again");
    // The hub answers next time: no pins, sent once.
    s.deps.askHasPins = async () => false;
    s.fire.caught();
    await settle();
    assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
    assert.equal(r.kept(), 0);
  }
});

test("quick answers (N2): kept while the hub can't say, then pinned past the window: given up and said, never sent, the screen left where it is", async () => {
  const s = standIn("android");
  s.state.asks = { ask_1: approveAsk() };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.state.answers = [{ askId: "ask_1", value: "no", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(r.kept(), 1);
  // Tried again on the timer while the hub still can't say, until the answer is older than the window.
  await s.clock.advance(rt.JUST_TAKEN_MS);
  assert.equal(r.kept(), 1);
  says = true;
  await s.clock.advance(rt.ANSWER_RETRY_MS);
  assert.deepEqual(s.said.answered, []);
  // Kept for longer than the window: the member is busy elsewhere by now, so it is said, never opened over what they do.
  assert.deepEqual(s.said.opened, [], "no navigation for an answer kept past the window");
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0);
});

test("quick answers: a kept answer that resolves pinned on a resume is said only; one just taken on that resume opens its ask", async () => {
  const s = standIn("ios");
  s.state.asks = { ask_old: approveAsk({ id: "ask_old" }), ask_new: approveAsk({ id: "ask_new" }) };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.state.answers = [{ askId: "ask_old", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(r.kept(), 1, "the hub can't say yet: kept");
  says = true;
  s.state.answers = [{ askId: "ask_new", value: "no", at: 2 }];
  s.fire.resume();
  await settle();
  assert.deepEqual(s.said.answered, [], "neither is sent");
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_new" }], "only the one just taken opens");
  assert.deepEqual(told.sort(), ["ask_new", "ask_old"], "both are said");
  assert.equal(r.kept(), 0);
});

test("quick answers: taken on a resume while the hub can't say, then pinned on a catch-up in that resume: its ask opens once, and is said", async () => {
  const s = standIn("ios");
  s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }), ask_3: approveAsk({ id: "ask_3" }) };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // Back from the lock screen, offline: both answers are taken and kept, nothing opened yet.
  s.state.answers = [
    { askId: "ask_1", value: "yes", at: 1 },
    { askId: "ask_2", value: "no", at: 1 },
  ];
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 2);
  assert.deepEqual(s.said.opened, []);
  assert.deepEqual(told, []);
  // The line catches up in that same resume, well inside the window: the first opens, both are said.
  says = true;
  await s.clock.advance(rt.ANSWER_RETRY_MS - 1);
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.answered, [], "never sent");
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }], "opened once, for the first");
  assert.deepEqual(told, ["ask_1", "ask_2"]);
  assert.equal(r.kept(), 0);
  // Another pinned answer later in the same resume is said, never opened over the first.
  s.state.answers = [{ askId: "ask_3", value: "yes", at: 2 }];
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }], "one Inbox per resume");
  assert.deepEqual(told, ["ask_1", "ask_2", "ask_3"]);
});

test("quick answers: two pinned answers given in two glances at Notification Center each open their ask; a glance with none is no return", async () => {
  for (const kind of ["ios", "android"]) {
    const s = standIn(kind);
    s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }), ask_3: approveAsk({ id: "ask_3" }) };
    const told = [];
    s.deps.askHasPins = async () => true;
    s.deps.onPinnedQuickAnswer = (id) => told.push(id);
    const r = rt.startBridgeRuntime(s.deps);
    await settle();
    const glance = () => s.fire.resume({ fromBackground: false });
    for (const askId of ["ask_1", "ask_2"]) {
      s.state.answers = [{ askId, value: "yes", at: 1 }];
      glance();
      await settle();
    }
    assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }, { kind: "inbox", id: "ask_2" }], `${kind}: each opens its ask`);
    assert.deepEqual(told, ["ask_1", "ask_2"]);
    // A glance that brought none starts no return: an answer taken later in this one is said only.
    glance();
    await settle();
    s.state.answers = [{ askId: "ask_3", value: "yes", at: 2 }];
    s.fire.caught();
    await settle();
    assert.equal(s.said.opened.length, 2, `${kind}: one Inbox per return still`);
    assert.deepEqual(told, ["ask_1", "ask_2", "ask_3"]);
    assert.deepEqual(s.said.answered, [], "never sent");
    r.stop();
  }
});

test("quick answers: an owner prompt's own sheet coming down (a glance) starts no return, even with an answer waiting", async () => {
  const s = standIn("ios");
  s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }) };
  s.deps.askHasPins = async () => true;
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  assert.equal(s.said.opened.length, 1);
  s.prompts.endedAt = s.clock.now();
  s.state.answers = [{ askId: "ask_2", value: "yes", at: 2 }];
  s.fire.resume({ fromBackground: false });
  await settle();
  assert.equal(s.said.opened.length, 1, "the same return: said, not opened");
  r.stop();
});

test("quick answers: one kept across a later resume resolves pinned as said only; the next resume opens for its own", async () => {
  const s = standIn("android");
  s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }) };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 1);
  // The app leaves and comes back before the hub can say: the kept answer is from the resume before.
  says = true;
  s.fire.resume();
  await settle();
  assert.deepEqual(s.said.opened, [], "kept from an earlier resume: no navigation");
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0);
  // An answer taken on the next resume opens its own ask.
  s.state.answers = [{ askId: "ask_2", value: "no", at: 2 }];
  s.fire.resume();
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_2" }]);
  assert.deepEqual(told, ["ask_1", "ask_2"]);
  assert.deepEqual(s.said.answered, []);
});

test("quick answers: taken on a resume and pinned only after the window: said only, never opened", async () => {
  const s = standIn("ios");
  s.state.asks = { ask_1: approveAsk() };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 1);
  await s.clock.advance(rt.JUST_TAKEN_MS);
  says = true;
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.opened, [], "past the window: the screen is left where it is");
  assert.deepEqual(told, ["ask_1"]);
  assert.deepEqual(s.said.answered, []);
  assert.equal(r.kept(), 0);
});

test("quick answers: several pinned answers just taken open one ask, never flip from one to the next", async () => {
  const s = standIn("ios");
  s.state.asks = { ask_a: approveAsk({ id: "ask_a" }), ask_b: approveAsk({ id: "ask_b" }), ask_c: approveAsk({ id: "ask_c" }) };
  const told = [];
  s.deps.askHasPins = async () => true;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.state.answers = ["ask_a", "ask_b", "ask_c"].map((askId) => ({ askId, value: "yes", at: 1 }));
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 0);
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_a" }], "the first one, once");
  assert.deepEqual(told, ["ask_a", "ask_b", "ask_c"], "each is said (one toast, by its id)");
  assert.equal(r.kept(), 0);
});

/** Pin checks the test answers by hand, in the order they were asked. */
function heldPins(s) {
  const asked = [];
  s.deps.askHasPins = (id) => new Promise((r) => asked.push({ id, say: r }));
  return asked;
}

/** The App lock's prompt as the host runs it: up as the app comes back (before the runtime hears), then over. */
function ownerPrompt(s) {
  return {
    up: () => void s.prompts.busy++,
    done: () => {
      s.prompts.busy = Math.max(0, s.prompts.busy - 1);
      s.prompts.endedAt = s.clock.now();
    },
  };
}

test("quick answers: unlocked, the prompt sheet's own resume while the hub is asked is no new return; pinned, its ask opens once", async () => {
  const s = standIn("ios");
  let locked = true;
  s.deps.isLocked = () => locked;
  s.state.asks = { ask_1: approveAsk() };
  const told = [];
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const asked = heldPins(s);
  const prompt = ownerPrompt(s);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // The member comes back from the lock screen: the App lock prompts first, then the runtime hears the return.
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  await s.clock.advance(60_000);
  prompt.up();
  s.fire.resume();
  await settle();
  assert.equal(s.state.answers.length, 1, "behind the lock: untaken");
  // Face ID passes; the unlock drains, and the hub is asked of the pins.
  prompt.done();
  locked = false;
  const drained = r.drain();
  await settle();
  assert.deepEqual(asked.map((a) => a.id), ["ask_1"]);
  // The sheet comes down: iOS says the app is active again, inside the grace.
  await s.clock.advance(rt.PROMPT_GRACE_MS - 1);
  s.fire.resume();
  await settle();
  asked[0].say(true);
  assert.equal(await drained, 0);
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }], "opened once");
  assert.deepEqual(told, ["ask_1"]);
  assert.deepEqual(s.said.answered, [], "never sent");
  assert.equal(r.kept(), 0);
});

test("quick answers: unlocked, kept while the hub can't say, past the prompt sheet's own resume: pinned on catch-up, its ask opens once", async () => {
  const s = standIn("ios");
  let locked = true;
  s.deps.isLocked = () => locked;
  s.state.asks = { ask_1: approveAsk() };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const prompt = ownerPrompt(s);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  await s.clock.advance(60_000);
  prompt.up();
  s.fire.resume();
  await settle();
  prompt.done();
  locked = false;
  assert.equal(await r.drain(), 0);
  assert.equal(r.kept(), 1, "the hub can't say yet: kept");
  // The sheet's own resume, inside the grace: still the same return.
  await s.clock.advance(rt.PROMPT_GRACE_MS - 1);
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 1);
  assert.deepEqual(s.said.opened, []);
  // The line catches up: pinned, and the member came back for it in this return.
  says = true;
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }], "opened once");
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0);
  s.fire.caught();
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }]);
  assert.deepEqual(s.said.answered, []);
});

test("quick answers: a real return while the App lock's prompt is up is a new return; one kept from before is said only, a fresh one opens", async () => {
  const s = standIn("ios");
  let locked = false;
  s.deps.isLocked = () => locked;
  s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }) };
  const pins = {};
  const told = [];
  s.deps.askHasPins = async (id) => pins[id];
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const prompt = ownerPrompt(s);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  // One return: an answer the hub can't place yet is kept.
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 1);
  // The app goes to the back and locks; seconds later (inside the answer window, a prompt long over) it comes back.
  locked = true;
  s.prompts.endedAt = s.clock.now() - 60_000;
  await s.clock.advance(5_000);
  s.state.answers = [{ askId: "ask_2", value: "no", at: 2 }];
  prompt.up();
  s.fire.resume();
  await settle();
  assert.deepEqual(s.said.opened, []);
  // Unlocked: both pinned.
  pins.ask_1 = true;
  pins.ask_2 = true;
  prompt.done();
  locked = false;
  assert.equal(await r.drain(), 0);
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_2" }], "only the one taken in this return opens");
  assert.deepEqual(told, ["ask_1", "ask_2"]);
  assert.equal(r.kept(), 0);
  assert.deepEqual(s.said.answered, []);
});

test("quick answers: a resume blip while the hub is asked never flips from one pinned answer to the next", async () => {
  const s = standIn("android");
  s.state.asks = { ask_a: approveAsk({ id: "ask_a" }), ask_b: approveAsk({ id: "ask_b" }) };
  const told = [];
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const asked = heldPins(s);
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.state.answers = ["ask_a", "ask_b"].map((askId) => ({ askId, value: "yes", at: 1 }));
  const drained = r.drain();
  await settle();
  assert.deepEqual(asked.map((a) => a.id), ["ask_a"]);
  asked[0].say(true);
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_a" }]);
  assert.deepEqual(asked.map((a) => a.id), ["ask_a", "ask_b"]);
  // Not a prompt (none ended lately): the app blips out and back while the hub is asked of the second.
  await s.clock.advance(rt.PROMPT_GRACE_MS);
  s.fire.resume();
  await settle();
  asked[1].say(true);
  await drained;
  await settle();
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_a" }], "the first, once; never flipped to the second");
  assert.deepEqual(told, ["ask_a", "ask_b"]);
  assert.deepEqual(s.said.answered, []);
  assert.equal(r.kept(), 0);
});

test("pinsReadUnknown: only a hub that has no pins read at all; any other failure says nothing about the pins", () => {
  assert.equal(rt.pinsReadUnknown(new Error("`deliverables.pins` is not one of the reads")), true);
  assert.equal(rt.pinsReadUnknown(new Error("unknown variant `deliverables.pins`, expected one of `board.read`, …")), true);
  assert.equal(rt.pinsReadUnknown("`deliverables.pins` is not one of the reads"), true);
  for (const e of [new Error("offline"), new Error("the line dropped"), new Error("timed out"), new Error("`board.read` is not one of the reads"), new Error("deliverables.pins: the ask is not yours"), new Error("unknown variant `deliverables.notes`"), null, undefined, 42, {}]) {
    assert.equal(rt.pinsReadUnknown(e), false, String(e?.message ?? e));
  }
});

test("quick answers (N2): with no pin check given (older hosts, tests), answers go as before", async () => {
  const s = standIn("ios");
  assert.equal(s.deps.askHasPins, undefined);
  s.state.asks = { ask_1: approveAsk() };
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 1);
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
});

// ------------------------------------------------------------------ the hub refuses a lock-screen answer to a pinned ask (M1)

/** The hub's refusal of a lock-screen answer to an ask that pins a file, as the line hands it (`ask.answer`). */
const PINNED_PUSH_REASON = (() => {
  const rust = readFileSync(resolve(SRC, "../../../crates/record/src/reduce/ask.rs"), "utf8");
  const m = /const PINNED_PUSH_REFUSED: &str = "([^"]+)";/.exec(rust);
  assert.ok(m, "the record's refusal is where the client reads it from");
  return m[1];
})();
/** The refusal from a hub before it was typed: `not_allowed`, told by its words. Kept for a hub not updated yet. */
const pinnedRefusal = () => ({ ok: false, reason: `not allowed: ${PINNED_PUSH_REASON}`, rejected: { why: "not_allowed", reason: PINNED_PUSH_REASON } });

test("pinnedPushRefusal (M1): only an older hub's not_allowed for a pinned ask from a push notification", () => {
  assert.equal(rt.pinnedPushRefusal(pinnedRefusal()), true);
  // Either the record's words or the line's own say it.
  assert.equal(rt.pinnedPushRefusal({ ok: false, rejected: { why: "not_allowed", reason: PINNED_PUSH_REASON } }), true);
  assert.equal(rt.pinnedPushRefusal({ ok: false, reason: `not allowed: ${PINNED_PUSH_REASON}`, rejected: { why: "not_allowed" } }), true);
  for (const out of [
    true,
    false,
    { ok: true },
    null,
    undefined,
    { ok: false },
    { ok: false, reason: `not allowed: ${PINNED_PUSH_REASON}` },
    { ok: false, reason: PINNED_PUSH_REASON, rejected: { why: "conflict", reason: PINNED_PUSH_REASON } },
    { ok: false, reason: "not allowed: this ask is for another member", rejected: { why: "not_allowed", reason: "this ask is for another member" } },
    { ok: false, reason: "the ask is answered", rejected: { why: "conflict", reason: "the ask is answered" } },
    { ok: false, rejected: { why: "not_allowed", reason: "pinned deliverables are read-only" } },
    { ok: false, rejected: null },
  ]) {
    assert.equal(rt.pinnedPushRefusal(out), false, JSON.stringify(out));
  }
});

/** The same refusal as the hub types it (`Rejected::PinnedPush`, m1 Phase B). */
const typedPinnedRefusal = () => ({ ok: false, reason: PINNED_PUSH_REASON, rejected: { why: "pinned_push", reason: PINNED_PUSH_REASON } });

test("pinnedPushRefusal (m1): the record refuses with the kind the client reads, its reason as the line's own words", () => {
  const ask = readFileSync(resolve(SRC, "../../../crates/record/src/reduce/ask.rs"), "utf8");
  assert.match(ask, /if is_push_through\(through\) && ask_has_pinned_deliverables\(ctx, &ask\.id\)\? \{\s*return no\(Rejected::pinned_push\(PINNED_PUSH_REFUSED\)\);\s*\}/);
  const event = readFileSync(resolve(SRC, "../../../crates/proto/src/event.rs"), "utf8");
  // `PinnedPush` in snake case under the `why` tag is `pinned_push`; its words carry no prefix.
  assert.match(event, /#\[serde\(tag = "why", rename_all = "snake_case"\)\]\s*pub enum Rejected \{/);
  assert.match(event, /#\[error\("\{reason\}"\)\]\s*PinnedPush \{ reason: String \},/);
});

test("pinnedPushRefusal (m1): the typed `pinned_push` is one by its kind alone, with or without the English words", () => {
  for (const out of [
    typedPinnedRefusal(),
    { ok: false, rejected: { why: "pinned_push" } },
    { ok: false, reason: null, rejected: { why: "pinned_push", reason: null } },
    { ok: false, reason: "worded another way", rejected: { why: "pinned_push", reason: "worded another way" } },
  ]) {
    assert.equal(rt.pinnedPushRefusal(out), true, JSON.stringify(out));
  }
  for (const out of [
    { ok: true, rejected: { why: "pinned_push", reason: PINNED_PUSH_REASON } },
    { rejected: { why: "pinned_push" } },
    { ok: false, why: "pinned_push", reason: PINNED_PUSH_REASON },
    { ok: false, reason: "pinned_push" },
    { ok: false, rejected: "pinned_push" },
    { ok: false, rejected: ["pinned_push"] },
    { ok: false, rejected: {} },
    { ok: false, reason: PINNED_PUSH_REASON, rejected: { why: null, reason: PINNED_PUSH_REASON } },
    { ok: false, reason: PINNED_PUSH_REASON, rejected: { why: "invalid", reason: PINNED_PUSH_REASON } },
    { ok: false, rejected: { why: "conflict", reason: "pinned_push" } },
    { ok: false, rejected: { why: "not_allowed", reason: "pinned_push" } },
    { ok: false, rejected: { why: "PINNED_PUSH" } },
    { ok: false, rejected: { why: ["pinned_push"] } },
  ]) {
    assert.equal(rt.pinnedPushRefusal(out), false, JSON.stringify(out));
  }
});

test("quick answers (m1): a hub's typed `pinned_push` refusal opens the ask in the Inbox and is said, never dropped", async () => {
  const s = standIn("ios");
  const told = [];
  s.state.asks = { ask_1: approveAsk() };
  s.deps.askHasPins = async () => false;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.deps.answer = async (ask, part, value) => (s.said.answered.push([ask, part, value]), { ok: false, rejected: { why: "pinned_push" } });
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 0);
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }]);
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0, "refused for good: never sent again");
});

test("quick answers (M1): a pin that lands after the check: the hub's refusal opens the ask in the Inbox and is said, never dropped", async () => {
  const s = standIn("ios");
  const told = [];
  s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }) };
  s.deps.askHasPins = async () => false;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.deps.answer = async (ask, part, value) => (s.said.answered.push([ask, part, value]), ask === "ask_1" ? pinnedRefusal() : { ok: true });
  s.state.answers = [
    { askId: "ask_1", value: "yes", at: 1 },
    { askId: "ask_2", value: "no", at: 1 },
  ];
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 1, "only the one the hub took counts");
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"], ["ask_2", "p1", "no"]]);
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }]);
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0, "refused for good: never sent again");
  s.fire.caught();
  await settle();
  assert.equal(s.said.answered.length, 2);
  assert.deepEqual(told, ["ask_1"]);
});

test("quick answers (M1): with no pin check (older hosts), the hub's pinned refusal is held back the same way", async () => {
  const s = standIn("android");
  const told = [];
  assert.equal(s.deps.askHasPins, undefined);
  s.state.asks = { ask_1: approveAsk() };
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.deps.answer = async () => pinnedRefusal();
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 0);
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_1" }]);
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0);
});

/** An answer the hub holds until the test says: its writes are kept in `said.answered`. */
function stalledAnswer(s) {
  const out = { say: null };
  s.deps.answer = (ask, part, value) => (s.said.answered.push([ask, part, value]), new Promise((r) => (out.say = r)));
  return out;
}

test("quick answers (m2): a pinned refusal the hub gives only after JUST_TAKEN_MS is said, its ask never opened", async () => {
  const s = standIn("ios");
  const told = [];
  s.state.asks = { ask_1: approveAsk() };
  s.deps.askHasPins = async () => false;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const hub = stalledAnswer(s);
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  const drained = r.drain();
  await settle();
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
  // The member has long gone elsewhere by the time the hub answers.
  await s.clock.advance(rt.JUST_TAKEN_MS);
  hub.say(pinnedRefusal());
  assert.equal(await drained, 0);
  await settle();
  assert.deepEqual(s.said.opened, [], "late: never opened");
  assert.deepEqual(told, ["ask_1"], "still said");
  assert.equal(r.kept(), 0);
});

test("quick answers (m2): a pin check the hub answers only after JUST_TAKEN_MS is said, its ask never opened", async () => {
  const s = standIn("android");
  const told = [];
  s.state.asks = { ask_1: approveAsk() };
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const asked = heldPins(s);
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  const drained = r.drain();
  await settle();
  assert.deepEqual(asked.map((a) => a.id), ["ask_1"]);
  await s.clock.advance(rt.JUST_TAKEN_MS);
  asked[0].say(true);
  assert.equal(await drained, 0);
  await settle();
  assert.deepEqual(s.said.opened, []);
  assert.deepEqual(told, ["ask_1"]);
  assert.deepEqual(s.said.answered, [], "never sent");
  assert.equal(r.kept(), 0);
});

test("quick answers (m2): the App lock back on while the hub is asked: nothing opens or is said behind it; said once it opens, never sent again", async () => {
  const s = standIn("ios");
  let locked = false;
  s.deps.isLocked = () => locked;
  const told = [];
  s.state.asks = { ask_1: approveAsk() };
  s.deps.askHasPins = async () => false;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const hub = stalledAnswer(s);
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  const drained = r.drain();
  await settle();
  assert.deepEqual(s.said.answered, [["ask_1", "p1", "yes"]]);
  // The lock comes back on before the hub refuses (still inside JUST_TAKEN_MS).
  locked = true;
  hub.say(pinnedRefusal());
  assert.equal(await drained, 0);
  await settle();
  // From here the hub answers at once (and is recorded): were the held answer sent again, the test fails on the count
  // below rather than hanging on the stalled answer until the runner's timeout.
  s.deps.answer = async (ask, part, value) => (s.said.answered.push([ask, part, value]), true);
  assert.deepEqual(s.said.opened, [], "behind the lock: never opened");
  assert.deepEqual(told, [], "behind the lock: never said");
  assert.equal(r.kept(), 1, "kept to say once it opens");
  // Locked for longer than an answer is ever kept: still never dropped unsaid.
  await s.clock.advance(rt.ANSWER_KEPT_MS);
  s.fire.caught();
  await settle();
  assert.deepEqual(told, []);
  assert.equal(r.kept(), 1);
  locked = false;
  assert.equal(await r.drain(), 0);
  await settle();
  assert.deepEqual(told, ["ask_1"], "said once the lock opens");
  assert.deepEqual(s.said.opened, [], "long after it was taken: never opened");
  assert.equal(s.said.answered.length, 1, "the hub is never asked again");
  assert.equal(r.kept(), 0);
  s.fire.caught();
  await settle();
  assert.deepEqual(told, ["ask_1"], "once");
});

/** A lock-screen answer to `ask_1` the hub refused as pinned after the App lock came back on: held, still locked. */
async function heldBehindLock(s) {
  let locked = false;
  s.deps.isLocked = () => locked;
  const told = [];
  s.state.asks = { ask_1: approveAsk() };
  s.deps.askHasPins = async () => false;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const hub = stalledAnswer(s);
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  const r = rt.startBridgeRuntime(s.deps);
  const drained = r.drain();
  await settle();
  locked = true;
  hub.say(pinnedRefusal());
  assert.equal(await drained, 0);
  await settle();
  s.deps.answer = async (ask, part, value) => (s.said.answered.push([ask, part, value]), true);
  assert.equal(r.kept(), 1, "held");
  return { r, told, unlock: () => (locked = false) };
}

for (const [what, change] of [
  ["answered elsewhere", (a) => ({ ...a, parts: [{ ...a.parts[0], answer: { value: "no" } }] })],
  ["closed", (a) => ({ ...a, state: "closed" })],
  ["gone (a re-pair)", () => undefined],
]) {
  test(`quick answers (Mi1): a held pinned answer whose ask was ${what} while locked is dropped unsaid on unlock`, async () => {
    const s = standIn("ios");
    const { r, told, unlock } = await heldBehindLock(s);
    const now = change(s.state.asks.ask_1);
    if (now) s.state.asks.ask_1 = now;
    else delete s.state.asks.ask_1;
    unlock();
    assert.equal(await r.drain(), 0);
    await settle();
    assert.deepEqual(told, [], "no stale toast");
    assert.deepEqual(s.said.opened, []);
    assert.equal(s.said.answered.length, 1, "never sent again");
    assert.equal(r.kept(), 0, "let go of");
  });
}

test("quick answers (Mi1): a held pinned answer the copy can't place yet stays held, then is said once the ask is known open", async () => {
  const s = standIn("android");
  const { r, told, unlock } = await heldBehindLock(s);
  s.state.unknown.add("ask_1");
  unlock();
  assert.equal(await r.drain(), 0);
  await settle();
  assert.deepEqual(told, []);
  assert.equal(r.kept(), 1, "still held");
  // Long past the time an answer is kept: a held one never ages out.
  await s.clock.advance(rt.ANSWER_KEPT_MS);
  s.state.unknown.delete("ask_1");
  assert.equal(await r.drain(), 0);
  await settle();
  assert.deepEqual(told, ["ask_1"], "said");
  assert.equal(s.said.answered.length, 1, "never sent again");
  assert.equal(r.kept(), 0);
});

test("quick answers (Mi2): past MOST_KEPT_ANSWERS the oldest waiting answers go, never a held one", async () => {
  const s = standIn("ios");
  const { r, told, unlock } = await heldBehindLock(s);
  s.state.unknown.add("ask_1");
  unlock();
  // More answers the copy can't place than are ever kept, all taken after the held one.
  const ids = Array.from({ length: rt.MOST_KEPT_ANSWERS + 3 }, (_, i) => `ask_w${i}`);
  for (const id of ids) s.state.unknown.add(id);
  s.state.answers = ids.map((askId) => ({ askId, value: "yes", at: 2 }));
  assert.equal(await r.drain(), 0);
  await settle();
  assert.equal(r.kept(), rt.MOST_KEPT_ANSWERS + 1, "the newest waiting ones, and the held one");
  // The held one is still there to say; the oldest waiting ones were let go of.
  s.state.unknown.delete("ask_1");
  for (const id of ids) s.state.unknown.delete(id);
  s.state.asks = { ...s.state.asks, ...Object.fromEntries(ids.map((id) => [id, approveAsk({ id })])) };
  assert.equal(await r.drain(), rt.MOST_KEPT_ANSWERS);
  await settle();
  assert.deepEqual(told, ["ask_1"], "the held one is said, never evicted unsaid");
  assert.deepEqual(
    s.said.answered.slice(1).map(([ask]) => ask),
    ids.slice(-rt.MOST_KEPT_ANSWERS),
    "the newest waiting ones are sent",
  );
  assert.equal(r.kept(), 0);
});

test("quick answers (M1): a pinned refusal shares the one-Inbox-per-return policy with the pin check; other refusals are given up unsaid", async () => {
  const s = standIn("ios");
  const told = [];
  s.state.asks = { ask_a: approveAsk({ id: "ask_a" }), ask_b: approveAsk({ id: "ask_b" }), ask_c: approveAsk({ id: "ask_c" }), ask_d: approveAsk({ id: "ask_d" }) };
  s.deps.askHasPins = async (id) => id === "ask_a";
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  const other = { ok: false, reason: "the ask is answered", rejected: { why: "conflict", reason: "the ask is answered" } };
  s.deps.answer = async (ask) => (ask === "ask_b" ? pinnedRefusal() : ask === "ask_c" ? other : false);
  s.state.answers = ["ask_a", "ask_b", "ask_c", "ask_d"].map((askId) => ({ askId, value: "yes", at: 1 }));
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 0);
  assert.deepEqual(s.said.opened, [{ kind: "inbox", id: "ask_a" }], "the first held back opens, the refused one never flips the screen");
  assert.deepEqual(told, ["ask_a", "ask_b"], "each pinned one is said; another refusal is not");
  assert.equal(r.kept(), 0);
});

test("quick answers (M1): one kept from an earlier return and refused as pinned is said only, the screen left where it is", async () => {
  const s = standIn("android");
  s.state.asks = { ask_1: approveAsk() };
  let says;
  const told = [];
  s.deps.askHasPins = async () => says;
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.deps.answer = async () => pinnedRefusal();
  const r = rt.startBridgeRuntime(s.deps);
  await settle();
  s.state.answers = [{ askId: "ask_1", value: "yes", at: 1 }];
  s.fire.resume();
  await settle();
  assert.equal(r.kept(), 1, "the hub can't say yet: kept");
  // The app leaves and comes back; the check now says none, but the hub refuses the answer as pinned.
  says = false;
  s.fire.resume();
  await settle();
  assert.deepEqual(s.said.opened, [], "kept from an earlier return: no navigation");
  assert.deepEqual(told, ["ask_1"]);
  assert.equal(r.kept(), 0);
});

test("quick answers (M1): an answer that throws as it is handed over is given up, unsaid, and the drain goes on", async () => {
  const s = standIn("ios");
  const told = [];
  s.state.asks = { ask_1: approveAsk(), ask_2: approveAsk({ id: "ask_2" }) };
  s.deps.onPinnedQuickAnswer = (id) => told.push(id);
  s.deps.answer = (ask) => {
    if (ask === "ask_1") throw new Error("sync throw");
    return Promise.resolve(null);
  };
  s.state.answers = ["ask_1", "ask_2"].map((askId) => ({ askId, value: "yes", at: 1 }));
  const r = rt.startBridgeRuntime(s.deps);
  assert.equal(await r.drain(), 0);
  assert.deepEqual(told, []);
  assert.deepEqual(s.said.opened, []);
});

test("mobile README (M2): a native QuickApproveTransport is bound to through: push and the hub's pinned-ask refusal", () => {
  const readme = readFileSync(resolve(SRC, "../../../mobile/README.md"), "utf8");
  // Wrapped Markdown read as one line: a phrase may break across lines.
  const section = readme.slice(readme.indexOf("### Pinned asks and the `QuickApproveTransport` contract"), readme.indexOf("## Replying from the lock screen")).replace(/\s+/g, " ");
  assert.ok(section.length > 0, "the contract has its own section under Lock-screen answers");
  assert.match(section, /MUST:/);
  assert.match(section, /send every answer as `ask\.answer` with `through: "push"`/);
  assert.match(section, /leaves `quick_approve` out of the push for an ask that pins a file/);
  assert.match(section, /The refusal is `rejected\.why = "pinned_push"`/);
  assert.match(section, /A hub from before the kind says `rejected\.why = "not_allowed"` with the same reason/);
  assert.ok(section.includes(PINNED_PUSH_REASON.slice(0, PINNED_PUSH_REASON.indexOf(":"))), "the reason as the record says it");
  assert.match(section, /keep the queue entry/);
});

test("quick answers (N2): the drain checks pins after the part, before the answer; the host reads the hub with a 5 s cap", () => {
  const runtime = source("platform/bridgeRuntime.ts");
  const drain = runtime.slice(runtime.indexOf("const drainOnce = async"), runtime.indexOf("const drain = ()"));
  const at = (s) => drain.indexOf(s);
  assert.ok(at("quickAnswerPart(ask, a)") > 0 && at("quickAnswerPart(ask, a)") < at("deps.askHasPins") && at("deps.askHasPins") < at("deps.answer("), "part, then pins, then the answer");
  assert.match(drain, /const heldPinned = \(k: Kept\) => \{\s*if \(locked\(\)\) \{\s*k\.held = true;\s*left\.push\(k\);\s*return;\s*\}\s*if \(justTaken\(k\) && !opened && openedIn !== k\.resume && openedIn !== resumes\) \{\s*opened = true;\s*openedIn = resumes;\s*deps\.open\(\{ kind: "inbox", id: k\.answer\.askId \}\);\s*\}\s*deps\.onPinnedQuickAnswer\?\.\(k\.answer\.askId\);\s*\};/, "behind a lock that came back on, kept unsaid (m2); else one Inbox per pass and per return");
  // m2: one held behind the lock is said once it opens, never asked of the hub again, never aged out unsaid. Mi1: only
  // while its ask is still one the answer was for (read again first); kept held while the copy can't place it.
  assert.match(drain, /for \(const k of all\) \{\s*const a = k\.answer;\s*const ask = await deps\.askRow\(a\.askId\)\.catch\(\(\) => undefined\);\s*const part = quickAnswerPart\(ask, a\);\s*if \(k\.held\) \{(?:\s*\/\/[^\n]*)*\s*if \(part\) heldPinned\(k\);\s*else if \(ask === undefined\) left\.push\(k\);\s*continue;\s*\}/);
  assert.doesNotMatch(drain.slice(drain.indexOf("if (k.held) {"), drain.indexOf("if (part) {\n")), /deps\.answer\(|deps\.askHasPins/, "a held one is never asked of the hub again");
  // Mi2: the cap evicts only answers waiting to be sent, never a held one.
  assert.match(drain, /const waiting = left\.filter\(\(k\) => !k\.held\);/);
  assert.doesNotMatch(drain, /left\.slice\(-MOST_KEPT_ANSWERS\)/);
  assert.match(drain, /\.filter\(\(k\) => k\.held \|\| now - k\.taken < ANSWER_KEPT_MS\)/);
  assert.match(drain, /if \(pinned === true\) \{\s*heldPinned\(k\);\s*continue;\s*\}/);
  // The hub's own refusal of a pinned ask (a pin after the check, a host with no check) is held back the same way.
  assert.match(drain, /else if \(pinnedPushRefusal\(out\)\) heldPinned\(k\);/);
  assert.match(drain, /const takenNow = new Set<Kept>\(fresh\);/);
  assert.match(drain, /const justTaken = \(k: Kept\) => clock\.now\(\) - k\.taken < JUST_TAKEN_MS && \(takenNow\.has\(k\) \|\| k\.resume === resumes\);/, "just taken: lately as the hub answers (m2), and in this pass or this return");
  assert.match(drain, /let opened = false;/);
  assert.match(drain, /\.map\(\(answer\): Kept => \(\{ answer, taken: now, seen: catchUps, resume: resumes \}\)\)/, "each answer remembers the return it was taken in");
  assert.match(runtime, /const prompts = deps\.prompts \?\? ownerPrompts;/);
  const resumedFn = runtime.slice(runtime.indexOf("const resumed = (info?: ResumeInfo) => {"), runtime.indexOf("offs.push(platform.onResume(resumed))"));
  assert.match(resumedFn, /^const resumed = \(info\?: ResumeInfo\) => \{(?:\s*\/\/[^\n]*)*\s*const glance = info\?\.fromBackground === false && \(focused \|\| \(backHidden && !blurred\)\);(?:\s*\/\/[^\n]*)*\s*if \(!glance && clock\.now\(\) - prompts\.endedAt >= PROMPT_GRACE_MS\) resumes\+\+;/, "a real return counts one before it drains; a prompt's sheet does not");
  assert.doesNotMatch(resumedFn, /prompts\.busy/, "the App lock's own prompt is up as a real return lands: never weighed");
  assert.equal(rt.JUST_TAKEN_MS, 30_000);
  assert.equal((drain.match(/deps\.open\(/g) ?? []).length, 1, "the one place the drain navigates");
  assert.match(drain, /if \(pinned !== false\) \{\s*left\.push\(k\);\s*continue;\s*\}/);
  const host = source("shell/BridgeRuntime.tsx");
  assert.match(host, /import \{ readPins \} from "\.\.\/deliverables\/readPins";/);
  assert.match(host, /const PIN_CHECK_MS = 5_000;/);
  const fn = host.slice(host.indexOf("function askHasPins("), host.indexOf("/** The hub's id"));
  // A refusal is unknown (kept), but for a hub with no pins read at all: it pins nothing (false).
  assert.match(fn, /readPins\(\{ ask \}\)\.then\(\s*\(r\) => \(r\.deliverables\?\.length \?\? 0\) > 0,\s*\(e: unknown\) => \(pinsReadUnknown\(e\) \? false : undefined\),\s*\)/);
  assert.match(fn, /Promise\.race\(\[read, late\]\)\.finally\(\(\) => clearTimeout\(timer\)\)/);
  assert.match(host, /\n\s+askHasPins,\n/);
  // One id: answers held back in one pass, or pass after pass, change one toast in place, never stack.
  assert.match(host, /const PINNED_QUICK_ANSWER_TOAST = "pinned-quick-answer";/);
  assert.match(host, /onPinnedQuickAnswer: \(\) => toast\(\{ id: PINNED_QUICK_ANSWER_TOAST, text: t\("shell\.push\.reviewFile"\), tone: "neutral", icon: "i-ask" \}\)/);
  assert.equal(SHELL_WORDS["push.reviewFile"], "Review the pinned file before answering.");
  // The hub's answer is handed on as it came (its refusal with it), never cut down to taken or not.
  assert.match(host, /answer: async \(ask, part, value\) => await answering\(\[ask\], send\("ask\.answer", \{ ask, part, value: \{ kind: value \}, through: "push" \}\)\)\.answer,/);
  assert.doesNotMatch(host, /through: "push" \}\)\)?\.answer\)\.ok/);
});

// ------------------------------------------------------------------ Wave N6: Shortcuts' links

test("N7b: a widget's Dictate behind the App lock is never trusted to start the mic, as it comes or once read back", async () => {
  let kept = null;
  let locked = false;
  let unlockDuringRead = false;
  let lockDuringRead = false;
  const s = standIn("android", {
    intents: {
      pending: async () => {
        // The read crosses to the app and back: the lock may change meanwhile.
        await Promise.resolve();
        if (unlockDuringRead) locked = false;
        if (lockDuringRead) locked = true;
        return kept;
      },
    },
  });
  s.deps.isLocked = () => locked;
  const intents = [];
  s.deps.openIntent = (intent, trusted) => intents.push([intent, trusted]);
  rt.startBridgeRuntime(s.deps);
  await settle();
  const dictate = { action: "dictate", destination: { kind: "project", id: "prj_1" } };
  // Unlocked: the kept request starts the mic.
  kept = dictate;
  s.fire.link({ kind: "intent", action: "dictate", project: "prj_1" });
  await settle();
  // Locked as it comes: the composer only, even when the lock opens while the request is read back.
  kept = dictate;
  locked = true;
  unlockDuringRead = true;
  s.fire.link({ kind: "intent", action: "dictate", project: "prj_1" });
  await settle();
  unlockDuringRead = false;
  // Locked while the request is read back (the IPC in flight): the composer only.
  kept = dictate;
  locked = false;
  lockDuringRead = true;
  s.fire.link({ kind: "intent", action: "dictate", project: "prj_1" });
  await settle();
  lockDuringRead = false;
  // An Ask's words still prefill its composer behind the lock: never sent, nothing started.
  kept = { action: "ask", prompt: "hi", destination: { kind: "assistant" } };
  locked = true;
  s.fire.link({ kind: "intent", action: "ask" });
  await settle();
  assert.deepEqual(intents, [
    [dictate, true],
    [dictate, false],
    [dictate, false],
    [{ action: "ask", prompt: "hi", destination: { kind: "assistant" } }, true],
  ]);
});

test("N7b: the shell drops a queued dictation behind the App lock: at arrival, when its place is known, and as the lock engages", () => {
  const host = source("shell/BridgeRuntime.tsx");
  const fn = host.slice(host.indexOf("function openIntent("), host.indexOf("/** The places the native share sheet"));
  assert.match(fn, /function openIntent\(intent: PendingAppIntent, trusted: boolean, isLocked: \(\) => boolean\): void \{/);
  // Where it asked (a widget's Dictate with no project: Home), the lock read as it comes and as its place is known.
  assert.match(fn, /placeIntent\(intent, trusted, isLocked, destinationReads, \(to, words\) => handOff\(to, words, \[\]\)\);/, "still goes there, mic or not");
  assert.doesNotMatch(fn, /\?\? \{ kind: "assistant" \}/, "no Assistant default for a request that named no place");
  assert.doesNotMatch(host, /queueDictationStart\(/, "the shell queues no dictation itself (`placeIntent` does)");
  const handoff = source("platform/shareHandoff.ts");
  assert.equal((handoff.match(/queueDictationStart\(to\)/g) ?? []).length, 1, "the one place a dictation is queued");
  assert.match(handoff, /if \(intent\.action === "dictate" && trusted && mayStart\(\)\) queueDictationStart\(to\);/);
  assert.match(host, /openIntent: \(intent, trusted\) => openIntent\(intent, trusted, \(\) => lock\.state\(\)\.locked\)/);
  const changed = host.slice(host.indexOf("const changed = (s: AppLockState) => {"), host.indexOf("const lock = createAppLock({"));
  assert.match(changed, /if \(s\.locked\) clearDictationStart\(\);/);
  // The link opener presses no mic: a widget's Dictate comes only as a Shortcut's request.
  const opener = host.slice(host.indexOf("function openTarget(t: DeepLinkTarget) {"), host.indexOf("/** The ask toasts up now"));
  assert.doesNotMatch(opener, /dictat/i);
  assert.doesNotMatch(host, /startDictationWhenReady/);
});

test("N6: a Shortcut's link opens what the app kept; a bare link from elsewhere never starts a dictation", async () => {
  let kept = null;
  const s = standIn("ios", { intents: { pending: async () => kept } });
  const intents = [];
  s.deps.openIntent = (intent, trusted) => intents.push([intent, trusted]);
  rt.startBridgeRuntime(s.deps);
  await settle();
  kept = { action: "dictate", destination: { kind: "project", id: "prj_1" } };
  s.fire.link({ kind: "intent", action: "dictate", project: "prj_1" });
  await settle();
  // Nothing kept (another app opened `pill://intent/dictate`): only the composer, never the mic.
  kept = null;
  s.fire.link({ kind: "intent", action: "dictate", project: "prj_2" });
  s.fire.link({ kind: "intent", action: "inbox" });
  s.fire.link({ kind: "intent", action: "ask" });
  await settle();
  assert.deepEqual(intents, [
    [{ action: "dictate", destination: { kind: "project", id: "prj_1" } }, true],
    [{ action: "ask", destination: { kind: "project", id: "prj_2" } }, false],
    [{ action: "inbox" }, false],
    [{ action: "ask", destination: { kind: "assistant" } }, false],
  ]);
  assert.deepEqual(s.said.opened, [], "never opened as a page link");
  // M4: a kept request is trusted only for the link it stands for (its action and project); another link is only itself.
  intents.length = 0;
  kept = { action: "dictate", destination: { kind: "project", id: "prj_1" } };
  s.fire.link({ kind: "intent", action: "dictate", project: "prj_9" });
  await settle();
  kept = { action: "ask", prompt: "hi", destination: { kind: "assistant" } };
  s.fire.link({ kind: "intent", action: "dictate" });
  await settle();
  kept = { action: "ask", prompt: "hi", destination: { kind: "project", id: "prj_1" } };
  s.fire.link({ kind: "intent", action: "ask" });
  await settle();
  kept = { action: "ask", prompt: "hi", destination: { kind: "assistant" } };
  s.fire.link({ kind: "intent", action: "ask" });
  await settle();
  assert.deepEqual(intents, [
    [{ action: "ask", destination: { kind: "project", id: "prj_9" } }, false],
    [{ action: "ask", destination: { kind: "assistant" } }, false],
    [{ action: "ask", destination: { kind: "assistant" } }, false],
    [{ action: "ask", prompt: "hi", destination: { kind: "assistant" } }, true],
  ]);
  // A share with files and a place is handed over whole.
  s.state.share = { text: "t", destination: { kind: "assistant" }, files: [] };
  s.fire.link({ kind: "share" });
  await settle();
  assert.deepEqual(s.said.shared, [{ text: "t", destination: { kind: "assistant" }, files: [] }]);
});


// ------------------------------------------------------------------ in-app and push apart (itm_01MAESRC2W0KKSCG05QFDC3GS5)

test("channels: a line's in-app notification is said in the app while in front, a push's shown by the OS while not; each race ignored", async () => {
  const s = standIn("desktop");
  rt.startBridgeRuntime(s.deps);
  await settle();
  // Not in front: a push is the OS's; an in-app one meant for a screen in use is not shown over it.
  s.fire.notify({ v: 1, id: "a", kind: "thread_done", title: "Done", channel: "push", collapse_id: "thread:thr_1" });
  s.fire.notify({ v: 1, id: "b", kind: "thread_done", title: "Done", channel: "in_app" });
  assert.deepEqual(s.said.shown.map((n) => n.id), ["a"]);
  assert.deepEqual(s.said.toasts, []);
  // In front: every kind sent in-app is said (the hub chose), a push meant for a screen away is not.
  s.fire.focus(true);
  s.fire.notify({ v: 1, id: "c", kind: "thread_done", title: "Release", body: "It finished", channel: "in_app", collapse_id: "thread:thr_1", deep_link: "pill://thread/thr_1" });
  s.fire.notify({ v: 1, id: "d", kind: "inbox_notice", title: "Report", channel: "push" });
  s.fire.notify({ v: 1, id: "e", kind: "in_app_assistant", title: "Robin", body: "Booked", channel: "in_app" });
  assert.equal(s.said.shown.length, 1, "no OS alert in front");
  assert.deepEqual(s.said.toasts, [["Release", { kind: "thread", id: "thr_1" }, "It finished"], ["Robin", undefined, "Booked"]]);
  assert.deepEqual(s.said.metas, [{ kind: "thread_done", collapseId: "thread:thr_1", body: "It finished" }, { kind: "in_app_assistant", body: "Booked" }]);
  // A dismissal takes what was said in the app down too.
  s.fire.dismiss({ collapse_id: "thread:thr_1", badge: 0 });
  assert.deepEqual(s.said.unsaid, ["thread:thr_1"]);
});

test("channels: a phone in front says its in-app notifications; its pushes stay the OS's", async () => {
  for (const kind of ["ios", "android"]) {
    const s = standIn(kind);
    s.state.focused = true;
    rt.startBridgeRuntime(s.deps);
    await settle();
    s.fire.notify({ v: 1, id: "a", kind: "inbox_asks_nonblocking", title: "Ship?", channel: "in_app" });
    s.fire.notify({ v: 1, id: "b", kind: "task_done", title: "Task", channel: "in_app" });
    s.fire.notify({ v: 1, id: "c", kind: "task_done", title: "Task", channel: "push" });
    assert.deepEqual(s.said.toasts, [["Ship?"], ["Task"]], kind);
    assert.deepEqual(s.said.shown, [], kind);
  }
});

test("channels: a device's push switched off keeps its registration; only the master switch or the device's Off lets it go", () => {
  assert.equal(rt.pushWantedFrom({ notification_prefs: { push: { enabled: false } } }, "dev_1"), true, "the member's push off: still registered");
  assert.equal(rt.pushWantedFrom({ notification_prefs: { device_overrides: { dev_1: { push: { enabled: false } } } } }, "dev_1"), true, "the device's push off: still registered");
  assert.equal(rt.pushWantedFrom({ notification_prefs: { device_overrides: { dev_1: { enabled: false } } } }, "dev_1"), false, "Off");
});

test("channels model: the hub's precedence, In-app's calmer defaults, a device's channels kept whole, its tokens", () => {
  const p = model.prefsOf({});
  const on = (pr, ch, device = null, project = null) => model.CATEGORY_KEYS.filter((k) => model.categoryOnFor(pr, device, project, ch, k));
  assert.deepEqual(on(p, "in_app"), ["inbox_asks_blocking", "agent_pings"]);
  assert.deepEqual(on(p, "push"), ["in_app_assistant", "inbox_asks_blocking", "inbox_notices", "thread_done", "discussion_done", "agent_pings"]);
  // The owner's own: in the app blocking asks alone; pushed, every ask; the iPad Off.
  const only = (keys) => Object.fromEntries(model.CATEGORY_KEYS.map((k) => [k, keys.includes(k)]));
  const q = model.prefsOf({
    notification_prefs: {
      categories: { task_done: true },
      in_app: { categories: only(["inbox_asks_blocking"]) },
      push: { categories: only(["inbox_asks_blocking", "inbox_asks_nonblocking"]) },
      device_overrides: { ipad: { enabled: false }, desk: { push: { enabled: false }, in_app: { categories: { task_done: true } } } },
      project_overrides: { prj: { categories: { thread_done: true } } },
    },
  });
  assert.deepEqual(on(q, "in_app"), ["inbox_asks_blocking"]);
  assert.deepEqual(on(q, "push"), ["inbox_asks_blocking", "inbox_asks_nonblocking"]);
  assert.deepEqual(on(q, "in_app", "desk"), ["inbox_asks_blocking", "task_done"], "the device's own for the channel first");
  assert.deepEqual(on(q, "in_app", null, "prj"), ["inbox_asks_blocking", "thread_done"], "the project's over the member's for the channel");
  assert.equal(model.channelOnFor(q, "desk", "push"), false);
  assert.equal(model.channelOnFor(q, "desk", "in_app"), true);
  // The patches, as the record takes them.
  assert.deepEqual(model.channelSwitchPatch("in_app", false), { in_app: { enabled: false } });
  assert.deepEqual(model.channelSwitchPatch("in_app", true), { in_app: { enabled: null } });
  assert.deepEqual(model.channelPatch("push", "task_done", undefined), { push: { categories: { task_done: null } } });
  const desk = model.withChannel(q.devices.desk, "push", "thread_done", true);
  assert.deepEqual(model.overridePatch("device_overrides", "desk", desk), { device_overrides: { desk: { in_app: { categories: { task_done: true } }, push: { enabled: false, categories: { thread_done: true } } } } });
  const none = model.withChannel(model.withChannel(model.withChannel(desk, "push", null, undefined), "push", "thread_done", undefined), "in_app", "task_done", undefined);
  assert.deepEqual(model.overridePatch("device_overrides", "desk", none), { device_overrides: { desk: null } }, "nothing left lets it go");
  // Tokens: structured, never a sentence.
  assert.equal(model.overrideSays(q.devices.ipad), "Off");
  assert.equal(model.overrideSays(q.devices.desk), "Push off");
  assert.equal(model.overrideSays(model.withChannel(undefined, "in_app", null, false)), "In-app off");
  assert.equal(model.overrideSays(model.withChannel(model.withChannel(undefined, "in_app", null, false), "push", null, false)), "Off");
  assert.equal(model.overrideSays(undefined, false, { provider: "apns", enabled: false }), "Push off", "the registration's own switch off reads the same");
  assert.equal(model.overrideSays(model.withChannel(undefined, "push", "task_done", true)), "Custom");
  assert.deepEqual(model.CHANNELS.map((c) => c.name), ["Push", "In-app"]);
});

test("channels page: Delivery's six, the Push | In-app switcher over the categories, a device's two ways as pill segments, Off a preset", () => {
  const page = source("settings/Notifications.tsx");
  for (const name of ["Allow notifications", "In-app notifications", "Push notifications", "On this device", "Quiet while you're active"]) assert.ok(page.includes(`name="${name}"`), name);
  assert.match(page, /Send a test/);
  assert.match(page, /<ChannelSwitch value=\{ch\(\)\} onChange=\{setTuning\} off=\{!prefs\(\)\.enabled \|\| !chOn\(\)\} on=\{onCount\(prefs\(\), null, ch\(\), listed\(\)\)\} all=\{listed\(\)\.length\} \/>/);
  assert.match(page, /<ChannelSwitch value=\{ch\(\)\} onChange=\{setPicked\} off=\{!chOn\(ch\(\)\)\} on=\{onCount\(prefs\(\), props\.id, ch\(\), listed\(\)\)\} all=\{listed\(\)\.length\} \/>/);
  // The switcher's words count what is on and say what the way is; the way's own name is the choice's alone (never twice).
  assert.match(page, /<LWords name=\{props\.off \? "Off" : `\$\{props\.on\} of \$\{props\.all\} on`\} line=\{CHANNEL_HINTS\[props\.value\]\} \/>/);
  for (const hint of Object.values(model.CHANNEL_HINTS)) assert.doesNotMatch(hint, /^(Push|In-app)\b/, hint);
  assert.match(page, /onChange=\{\(on\) => setCategory\(ch\(\), c\.key, on\)\}/);
  assert.match(page, /const setCategory = \(way: ChannelKey, key: string, on: boolean\) => \(apart\(\) \? setApart : setPrefs\)\(memberCategoryPatch\(apart\(\), way, key, on\)\);/);
  // A device's page and a project's are plain switches (the owner's revision: no Default to pick).
  assert.match(page, /<LSwitch name="In-app notifications" checked=\{chOn\("in_app"\)\} disabled=\{!ready\(\)\} onChange=\{\(on\) => setChannel\("in_app", on\)\} \/>/);
  assert.match(page, /<LSwitch name="Push notifications" checked=\{chOn\("push"\)\} disabled=\{!ready\(\)\} onChange=\{\(on\) => setChannel\("push", on\)\} \/>/);
  assert.match(page, /<LSwitch\s+name=\{c\.name\}\s+checked=\{categoryOnFor\(prefs\(\), props\.id, null, ch\(\), c\.key\)\}\s+disabled=\{!ready\(\) \|\| !listOn\(\)\}\s+onChange=\{\(on\) => save\(deviceCategory\(apart\(\), over\(\), ch\(\), c\.key, on\)\)\}/, "a device's categories");
  assert.match(page, /<LSwitch\s+name=\{c\.name\}\s+checked=\{projectCategoryOn\(props\.prefs, props\.id, c\.key\)\}\s+disabled=\{props\.disabled\}\s+onChange=\{\(on\) => set\(c\.key, on\)\}/, "a project's");
  for (const gone of [/TriRow/, /\btriNamed\b/, /\bfollowOr\b/, /\bfromTri\b/, /\btriOf\b/, /type Tri\b/]) assert.doesNotMatch(page, gone, String(gone));
  // Custom is said beside the section's name, never as a chip among the ones to press.
  assert.match(page, /note=\{\s*<Show when=\{now\(\) === null\}>\s*<span class="u-chip nt-custom">Custom<\/span>/);
  // The page reads delivery, what notifies, each device; then the rest.
  const order = ["Delivery", "What notifies you", "Devices", "Badge and previews", "Quiet hours", "Projects"].map((n) => page.search(new RegExp(`<LSection name="${n}"( class="nt-list")?>`)));
  assert.ok(order.every((at, i) => at > 0 && (i === 0 || at > order[i - 1])), String(order));
  // One Push control: turning it on turns a registration's own switch back on too, first, the choices left as they
  // were when it is refused; a preset that reaches the device does the same.
  assert.match(page, /if \(ch === "push" && on && legacyOff\(\)\) \{\s*const meta = await wrote\("device\.set_push_meta", \{ device: props\.id, enabled: true \}\);\s*(?:\/\/[^\n]*\s*)?if \(meta !== true \|\| !apart\(\)\) return meta;\s*\}\s*return save\(withChannel\(over\(\), ch, null, on\)\);/);
  assert.match(page, /const on = p !== "off" && props\.legacyOff \? await wrote\("device\.set_push_meta", \{ device: props\.id, enabled: true \}\) : true;\s*const w = on === true \? await setPrefs\(presetPatch\(props\.id, p, updatesOffered\(\)\)\) : on;/);
  assert.match(page, /<Seg label="Channel" class="nt-ch-seg"/, "the switcher is named for what it picks");
  assert.doesNotMatch(page, /label="Tune"/);
  const css = readFileSync(resolve(SRC, "design/notifications.css"), "utf8");
  assert.doesNotMatch(css, /inset 0 0 0 1px/, "no ring on a chip");
  assert.doesNotMatch(css, /border: 1px/, "no box edge");
  assert.doesNotMatch(css, /nt-tri|--nt-follow/, "no three-way columns left");
  // Every list that holds switches or choices keeps one row height and dims a row whole; a project's lone switch has none.
  assert.match(css, /\.nt-list \.us-row:is\(\.us-tog:has\(> \.us-row-e > \.u-switch:disabled\), \.us-pick:has\(select:disabled\)\) \{\s*color: var\(--u-text-2\);/);
  for (const name of ["Delivery", "What notifies you", "Badge and previews", "Quiet hours"]) assert.ok(page.includes(`<LSection name="${name}" class="nt-list">`), name);
  assert.match(page, /<LSection name=\{PILL_UPDATES\} class="nt-list">/, "Pill updates too");
  // With Push off the assistant's own sound waits with the list it stands in.
  assert.match(page, /value=\{soundOf\(prefs\(\), ASSISTANT\)\} options=\{SOUNDS\} disabled=\{!me\(\) \|\| !prefs\(\)\.enabled \|\| !chOn\(\)\}/);
});

test("the switcher's count: the owner's own (in the app blocking asks alone; pushed, blocking and other asks), a device's over it", () => {
  const only = (...on) => Object.fromEntries(model.CATEGORY_KEYS.map((k) => [k, on.includes(k)]));
  const p = model.prefsOf({ notification_prefs: { in_app: { categories: only("inbox_asks_blocking") }, push: { categories: only("inbox_asks_blocking", "inbox_asks_nonblocking") }, device_overrides: { mac: { in_app: { categories: { task_done: true } } } } } });
  assert.deepEqual([model.onCount(p, null, "push", model.CATEGORIES), model.onCount(p, null, "in_app", model.CATEGORIES)], [2, 1]);
  assert.deepEqual([model.onCount(p, "mac", "push", model.CATEGORIES), model.onCount(p, "mac", "in_app", model.CATEGORIES)], [2, 2], "the device's own on top");
  assert.deepEqual([model.onCount(model.prefsOf({}), null, "push", model.CATEGORIES), model.onCount(model.prefsOf({}), null, "in_app", model.CATEGORIES)], [6, 2], "nothing chosen: each way's defaults");
});

test("BridgeRuntime: every in-app notification is said as its own toast under its collapse id, none over what shows it, and a dismissal takes it down", () => {
  const page = source("shell/BridgeRuntime.tsx");
  assert.match(page, /const saidToastId = \(collapseId: string\): string => `notify-\$\{collapseId\}`;/);
  assert.match(page, /if \(viewing\(target, place\(\)\.screen\)\) return;/);
  assert.match(page, /unsay: unsayHere,/);
  for (const kind of ["inbox_notice", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_ping", "in_app_assistant"]) assert.match(page, new RegExp(`\\b${kind}: \\{ icon:`), kind);
});

test("owner revision: no Default (…) on a device's page or a project's; each switch and choice shows what is in effect and saves the member's pick", () => {
  const page = source("settings/Notifications.tsx");
  const device = page.slice(page.indexOf("function DevicePage("), page.indexOf("function ProjectPage("));
  const project = page.slice(page.indexOf("function Overrides("), page.indexOf("function Presets(")) + page.slice(page.indexOf("function ProjectPage("));
  for (const [name, part] of [["device", device], ["project", project]]) {
    assert.ok(part.length > 500, name);
    assert.doesNotMatch(part, /Default \(/, `${name}: no Default (…) option`);
    assert.doesNotMatch(part, /"follow"|"default" \?|=== "default" \? undefined/, `${name}: no value that follows`);
  }
  assert.equal(model.inheritedName, undefined, "no Default (…) words left in the model");
  // Badge count, Lock-screen previews, Sound and the assistant's sound: the device's own, else what it gets now, among
  // the plain options; a pick saves it as the device's own.
  assert.match(device, /value=\{over\(\)\?\.badgeSource \?\? prefs\(\)\.badgeSource\}\s*options=\{badgeSources\(assistant\(\)\)\}\s*disabled=\{!ready\(\)\}\s*onChange=\{\(v\) => save\(withDeviceChoice\(over\(\), "badgeSource", v as BadgeSource\)\)\}/);
  assert.match(device, /<LChoice name="Lock-screen previews" value=\{over\(\)\?\.preview \?\? prefs\(\)\.preview\} options=\{PREVIEWS\} disabled=\{!ready\(\)\} onChange=\{\(v\) => save\(withDeviceChoice\(over\(\), "preview", v as Preview\)\)\} \/>/);
  assert.match(device, /<LChoice name="Sound" value=\{over\(\)\?\.sound \?\? prefs\(\)\.sound\} options=\{SOUNDS\} disabled=\{!ready\(\)\} onChange=\{\(v\) => save\(withDeviceChoice\(over\(\), "sound", v as Sound\)\)\} \/>/);
  assert.match(device, /value=\{over\(\)\?\.sounds\?\.\[ASSISTANT\] \?\? over\(\)\?\.sound \?\? soundOf\(prefs\(\), ASSISTANT\)\}\s*options=\{SOUNDS\}\s*disabled=\{!ready\(\) \|\| !listOn\(\)\}\s*onChange=\{\(v\) => save\(withDeviceSound\(over\(\), ASSISTANT, v as Sound\)\)\}/);
  // A project's switch: its own, else the member's.
  assert.match(project, /<LSwitch name="Notifications" checked=\{props\.over\?\.enabled \?\? props\.prefs\.enabled\} disabled=\{props\.disabled\} onChange=\{\(on\) => set\(null, on\)\} \/>/);
  assert.match(project, /const set = \(key: string \| null, on: boolean\) => save\(withOverride\(props\.over, key, on\)\);/);
  // Push on a device: off while the registration's own switch is off, else its own, else the member's.
  assert.match(device, /const pushOn = \(\) => !legacyOff\(\) && channelOnFor\(prefs\(\), props\.id, "push"\);/);

  // What the page shows is what is in effect: nothing chosen, the member's; a pick is kept as the device's own, even
  // when it is the same as the member's, and reads back the same.
  const np = { badge_source: "inbox_only", preview_privacy: "private", sound: "subtle", in_app: { categories: { task_done: true } } };
  const p = model.prefsOf({ notification_prefs: np });
  assert.equal(p.devices.mac?.badgeSource ?? p.badgeSource, "inbox_only");
  assert.equal(model.categoryOnFor(p, "mac", null, "in_app", "task_done"), true, "the member's choice shows on the device");
  const picked = model.withDeviceChoice(model.withChannel(undefined, "in_app", "task_done", false), "sound", "subtle");
  const patch = model.overridePatch("device_overrides", "mac", picked);
  assert.deepEqual(patch, { device_overrides: { mac: { sound: "subtle", in_app: { categories: { task_done: false } } } } }, "an explicit pick, even the member's own sound, is kept");
  const q = model.prefsOf({ notification_prefs: { ...np, ...patch } });
  assert.equal(model.categoryOnFor(q, "mac", null, "in_app", "task_done"), false);
  assert.equal(q.devices.mac.sound, "subtle");
  assert.equal(model.badgeSourceFor(q, "mac"), "inbox_only", "an unpicked choice still shows the member's");
  // Switches on a project: on, then off again, each saved as the project's own.
  const on = model.withOverride(undefined, "thread_done", true);
  assert.deepEqual(model.overridePatch("project_overrides", "prj", model.withOverride(on, "thread_done", false)), { project_overrides: { prj: { categories: { thread_done: false } } } });
});

test("owner revision: a project's switch reads On only where something reaches the member; while everything is off neither page draws one but Allow notifications", () => {
  const on = (np, key) => model.projectCategoryOn(model.prefsOf({ notification_prefs: np }), "prj", key);
  assert.equal(on({}, "inbox_notices"), true, "pushed as the app starts");
  assert.equal(on({}, "task_done"), false);
  // On for a push alone, and Push is off: nothing reaches the member, so Off; one of the app's own still does.
  assert.equal(on({ push: { enabled: false } }, "inbox_notices"), false);
  assert.equal(on({ push: { enabled: false } }, "agent_pings"), true);
  assert.equal(on({ push: { enabled: false }, in_app: { categories: { inbox_notices: true } } }, "inbox_notices"), true);
  // The project's own choice wins, either way.
  assert.equal(on({ project_overrides: { prj: { categories: { inbox_notices: false } } } }, "inbox_notices"), false);
  assert.equal(on({ push: { enabled: false }, project_overrides: { prj: { categories: { task_done: true } } } }, "task_done"), true);
  assert.equal(on({ project_overrides: { other: { categories: { inbox_notices: false } } } }, "inbox_notices"), true, "another project's is none of its");

  // Allow notifications off: the hub weighs it before any choice, so no switch is drawn that would read On.
  const page = source("settings/Notifications.tsx");
  assert.match(page, /const w = await setPrefs\(\{ enabled: on \}\);/);
  assert.match(page, /<LSection name="On every device">\s*<LRows>\s*<LSwitch name="Allow notifications" checked=\{false\} onChange=\{allow\} \/>/, "the one switch that holds everything back, there to turn on");
  assert.match(page, /<Show when=\{prefs\(\)\.enabled\} fallback=\{<AllOff \/>\}>\s*<Presets /, "a device's page says so in place of its presets");
  assert.match(page, /<Show when=\{prefs\(\)\.enabled\} fallback=\{<AllOff \/>\}>\s*<Overrides /, "a project's in place of its switches");
  assert.match(page, /const off = \(\) => !prefs\(\)\.enabled \|\| over\(\)\?\.enabled === false;/, "and nothing below them");
});

test("owner revision: a preset pressed again switches a registration's own push back on, even with no choices of the device's own", () => {
  const page = source("settings/Notifications.tsx");
  assert.match(page, /if \(busy\(\) \|\| \(p === saved\(\) && !\(p !== "off" && props\.legacyOff\)\)\) return;/);
  // Only where the ways are apart: elsewhere a preset leaves the registration's own switch alone.
  assert.match(page, /legacyOff=\{apart\(\) && legacyOff\(\)\} disabled=\{!ready\(\)\} \/>/);
  assert.equal(model.presetOf(undefined), "default", "nothing chosen reads Standard");
  // Standard itself reaches the device: it switches the registration on first, then lets the device's choices go.
  assert.match(page, /const on = p !== "off" && props\.legacyOff \? await wrote\("device\.set_push_meta", \{ device: props\.id, enabled: true \}\) : true;/);
  const off = { provider: "apns", enabled: false };
  assert.equal(model.overrideSays(undefined, false, off), "Push off");
  // On a preset that pushes, the row says what its Push switch does; where there is one list, the preset's name.
  for (const [preset, name] of [["messaging", "Messaging mode"], ["quiet", "Quiet"]]) {
    const kept = model.presetChoices(preset);
    assert.equal(model.overrideSays(kept, false, off, true), "Push off", `${name}, apart`);
    assert.equal(model.overrideSays(kept, false, off, false), name, `${name}, one list`);
    assert.equal(model.overrideSays(kept, false, { provider: "apns" }, true), name);
  }
  assert.equal(model.overrideSays(model.presetChoices("off"), false, off), "Off");
});

// ------------------------------------------------------------------ a hub from before in-app and push were apart

/** Whether a patch names a way (`in_app`, `push`) anywhere: such a hub drops the member's and refuses a device's. */
const namesAWay = (v) => !!v && typeof v === "object" && Object.entries(v).some(([k, x]) => k === "in_app" || k === "push" || namesAWay(x));

test("older hub: a category is one switch for both ways, the member's and a device's; no patch names a way", () => {
  assert.deepEqual(model.memberCategoryPatch(false, "push", "task_done", true), { categories: { task_done: true } });
  assert.deepEqual(model.memberCategoryPatch(true, "in_app", "task_done", true), { in_app: { categories: { task_done: true } } }, "apart: the way tuned alone");
  // A copy kept from a newer hub still holds each way's own: read and written as this hub weighs them, without them.
  const row = {
    notification_prefs: {
      categories: { task_done: true, thread_done: false },
      push: { enabled: false, categories: { task_done: false } },
      in_app: { categories: { inbox_notices: true } },
      device_overrides: { mac: { sound: "subtle", categories: { agent_pings: false }, push: { enabled: false }, in_app: { categories: { task_done: false } } }, pad: { push: { categories: { task_done: false } } } },
      project_overrides: { prj: { categories: { inbox_notices: false } } },
    },
  };
  const full = model.prefsOf(row);
  const p = model.withoutChannels(full);
  assert.deepEqual(full.devices.mac.channels.push, { enabled: false, categories: {} }, "the choices given are left as they were");
  for (const k of model.CATEGORY_KEYS) assert.equal(model.categoryOnFor(p, null, null, "push", k), full.categories[k], `${k}: the shared choice, else the record's default`);
  assert.equal(model.channelOnFor(p, null, "push") && model.channelOnFor(p, "mac", "push") && model.channelOnFor(p, "mac", "in_app"), true, "no way is off of itself");
  assert.equal(model.categoryOnFor(p, "mac", null, "push", "agent_pings"), false, "a device's own shared choice stands");
  assert.equal(model.categoryOnFor(p, "mac", null, "push", "task_done"), true);
  assert.equal(model.presetOf(p.devices.pad), "default", "a device that kept only a way's choices has none here");
  assert.equal(model.projectCategoryOn(p, "prj", "inbox_notices"), false);
  assert.equal(model.projectCategoryOn(p, "prj", "task_done"), true);
  // Every patch a device's page may send, each over the device's own choices whole.
  const own = p.devices.mac;
  const sent = [
    model.deviceCategory(false, own, "push", "task_done", false),
    model.withDeviceChoice(own, "badgeSource", "inbox_only"),
    model.withDeviceChoice(own, "preview", "private"),
    model.withDeviceSound(own, "in_app_assistant", "silent"),
  ].map((o) => model.overridePatch("device_overrides", "mac", o));
  assert.deepEqual(sent[0], { device_overrides: { mac: { categories: { agent_pings: false, task_done: false }, sound: "subtle" } } });
  for (const preset of model.PRESETS) sent.push(model.presetPatch("mac", preset.value));
  for (const patch of sent) assert.equal(namesAWay(patch), false, JSON.stringify(patch));
  assert.equal(namesAWay(model.overridePatch("device_overrides", "mac", model.deviceCategory(true, full.devices.mac, "push", "task_done", true))), true, "apart: it does name one");
});

test("older hub, and one that does not offer it: the page asks the welcome (feat:notification_channels), never sends a way before it knows, and draws one list", () => {
  const page = source("settings/Notifications.tsx");
  const frames = readFileSync(resolve(SRC, "../../sync/src/frames.ts"), "utf8");
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/notifications.rs"), "utf8");
  assert.match(frames, /export const NOTIFICATION_CHANNELS_FEATURE = "notification_channels_v1";/);
  assert.match(rust, /pub const NOTIFICATION_CHANNELS_FEATURE: &str = "notification_channels_v1";/, "the one name on both sides");
  // Unknown until the first welcome: the one list, as every gated part is; and no device's choices are sent till it says.
  const offered = source("settings/channelsApart.ts");
  assert.match(offered, /const channelsApart = \(\): boolean => hasFeature\("notification_channels"\);/);
  assert.match(offered, /const offersKnown = \(\): boolean => !!status\(\)\?\.features;/);
  assert.match(offered, /return channelsApart\(\) \? p : withoutChannels\(p\);/);
  assert.doesNotMatch(page, /\.until\(/, "no press waits for a line that may never come");
  assert.match(page, /async function setApart\(patch: Record<string, unknown>\): Promise<Wrote> \{\n  return hasFeatureIn\(the\(\)\.status, "notification_channels"\) \? setPrefs\(patch\) : /);
  // Every patch that may name a way goes by `setApart`; `setPrefs` is given none.
  assert.doesNotMatch(page, /setPrefs\((channelPatch|channelSwitchPatch|memberCategoryPatch|overridePatch\("device_overrides")/);
  assert.equal(page.match(/setApart\(channelSwitchPatch\(/g)?.length, 2);
  assert.match(page, /const ready = \(\) => !!me\(\) && offersKnown\(\);/);
  assert.match(page, /const save = async \(next: Override\): Promise<Wrote> => \(offersKnown\(\) \? \(apart\(\) \? setApart : setPrefs\)\(overridePatch\("device_overrides", props\.id, next\)\) : /);
  // Every switch, choice and preset of a device's page waits for it.
  const device = page.slice(page.indexOf("function DevicePage("), page.indexOf("function ProjectPage("));
  assert.doesNotMatch(device, /disabled=\{!me\(\)/);
  assert.equal(device.match(/disabled=\{!ready\(\)/g)?.length, 8);
  assert.equal(page.match(/<Show when=\{apart\(\)\}>\s*<ChannelSwitch /g)?.length, 2, "no switcher on the page nor a device's");
  assert.doesNotMatch(page, /\bprefsOf\(/, "each page reads the choices as this hub weighs them");
  // A device's Push there is its registration's own switch, where it has one.
  assert.match(page, /if \(!apart\(\)\) return wrote\("device\.set_push_meta", \{ device: props\.id, enabled: on \}\);/);
  assert.match(page, /<Show when=\{apart\(\) \|\| push\(\)\?\.provider\}>\s*<LSwitch name="Push notifications"/);
});

test("a hub's track: apart where it says feat:notification_channels, the one list where it only can (Stable), and until it has said", async () => {
  globalThis.__hub = null;
  const [C] = await loadMany(["settings/channelsApart"], {
    "../sync": "const status = () => globalThis.__hub;",
    "../features": 'const hasFeature = (id) => globalThis.__hub?.features?.includes("feat:" + id) === true;',
  });
  const member = { notification_prefs: { push: { enabled: false }, in_app: { categories: { task_done: true } } } };
  for (const [hub, apart] of [[null, false], [{}, false], [{ features: ["notification_channels_v1", "feat:notification_channels"] }, true], [{ features: ["notification_channels_v1"] }, false], [{ features: [] }, false]]) {
    globalThis.__hub = hub;
    assert.equal(C.channelsApart(), apart, JSON.stringify(hub));
    assert.equal(C.offersKnown(), !!hub?.features, JSON.stringify(hub));
    assert.equal(C.prefsHere(member).channels.push.enabled, apart ? false : undefined, "what was chosen for one way counts only there");
  }
  delete globalThis.__hub;
});

test("updates with the ways apart: pushed alone, by Push's own switch; the app says a release by its own", () => {
  const on = model.prefsOf({ notification_prefs: { categories: { updates: true }, in_app: { categories: { updates: true } } } });
  assert.equal(model.categoryOnFor(on, null, null, "push", model.UPDATES), true);
  assert.equal(model.categoryOnFor(on, null, null, "in_app", model.UPDATES), false, "never an in-app notification");
  assert.equal(model.categoryOnFor(model.prefsOf({ notification_prefs: { categories: { updates: true }, push: { categories: { updates: false } } } }), null, null, "push", model.UPDATES), false);
  // Of the page's own section, never of its list, nor of a device's In-app one.
  const page = source("settings/Notifications.tsx");
  assert.match(page, /checked=\{updatesPushed\(prefs\(\)\)\}\s*disabled=\{!me\(\) \|\| !prefs\(\)\.enabled \|\| !pushOn\(\)\}\s*onChange=\{\(on\) => setCategory\("push", UPDATES, on\)\}/);
  assert.match(page, /const listed = \(\) => categoriesHere\(assistant\(\)\)\.filter\(\(c\) => c\.key !== UPDATES \|\| ch\(\) === "push"\);/);
});

test("a registration's own push switched off reads Push off, whatever choice over it says on", () => {
  const stale = { categories: {}, channels: { push: { enabled: true, categories: {} } } };
  const off = { provider: "apns", enabled: false };
  assert.equal(model.registrationOff(off), true);
  for (const push of [null, {}, { enabled: false }, { provider: "apns" }, { provider: "apns", enabled: true }]) assert.equal(model.registrationOff(push), false, JSON.stringify(push));
  assert.equal(model.overrideSays(stale, false, off), "Push off");
  assert.notEqual(model.overrideSays(stale, false, { provider: "apns", enabled: true }), "Push off");
});
