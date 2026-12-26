// The Appearance store (src/appearance/store.ts) with a page small enough to hold here: a choice made is drawn, kept
// and followed by the app's other windows; joined to a hub the member's half is the hub's, sent as patches, taken back
// when it is refused, and gone where the hub does not offer it, so an older hub is never sent a field it does not know.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { SRC, load } from "./appearance-lib.mjs";

const attrs = new Map();
const style = new Map();
const kept = new Map();
const head = [];
const heard = {};
const meta = { name: "theme-color", content: "#121311" };
const root = {
  dataset: new Proxy({}, { get: (_t, k) => attrs.get(`data-${String(k).replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`), set: (_t, k, v) => (attrs.set(`data-${String(k).replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)}`, v), true) }),
  getAttribute: (k) => attrs.get(k) ?? null,
  setAttribute: (k, v) => void attrs.set(k, v),
  removeAttribute: (k) => void attrs.delete(k),
  toggleAttribute: (k, on) => void (on ? attrs.set(k, "") : attrs.delete(k)),
  style: { getPropertyValue: (k) => style.get(k) ?? "", setProperty: (k, v) => void style.set(k, v), removeProperty: (k) => void style.delete(k) },
};
const localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) };
const matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {} });
Object.assign(globalThis, {
  document: {
    documentElement: root,
    head: { append: (el) => void (head.includes(el) || head.push(el)) },
    createElement: () => ({ textContent: "", remove() { head.splice(head.indexOf(this), 1); } }),
    getElementById: (id) => head.find((e) => e.id === id) ?? null,
    querySelectorAll: () => [meta],
  },
  location: { search: "" },
  localStorage,
  matchMedia,
  requestAnimationFrame: (f) => setTimeout(f, 0),
});
globalThis.window = { matchMedia, document: globalThis.document, addEventListener: (k, f) => (heard[k] ??= []).push(f) };

const solid = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
const { createEffect, createRoot, createSignal, flush } = solid;
const S = await load("appearance/store.ts");
const { activePalette, activeTerminalPalette, sizesDrawn } = await load("appearance/active.ts");
const { metrics } = await load("appearance/metrics.ts");
const { lessMotion, onMotion } = await load("appearance/motion.ts");
const settle = async () => {
  flush();
  await new Promise((r) => setTimeout(r, 0));
  flush();
};
const said = () => Object.fromEntries([...attrs].filter(([k]) => k.startsWith("data-u-") && k !== "data-u-swap" && k !== "data-u-look"));
const fromOther = (key, value) => {
  if (value === null) kept.delete(key);
  else kept.set(key, value);
  for (const f of heard.storage) f({ key, newValue: value, storageArea: localStorage });
};

S.startAppearance();
beforeEach(async () => {
  S.forgetAppearance();
  S.changeDevice({ fontScale: 100, readingScale: null, codeScale: null, density: "default", readingWidth: "default", motion: "system" });
  await settle();
});

test("at the defaults nothing is on the page and nothing is kept", () => {
  assert.deepEqual([said(), style.size, head.length, [...kept.keys()]], [{}, 0, 0, []]);
  assert.equal(meta.content, "#121311");
});

test("a device choice is drawn, kept, and followed by another window", async () => {
  S.changeDevice({ fontScale: 116, density: "compact" });
  await settle();
  assert.deepEqual([said(), style.get("--u-scale"), metrics().text], [{ "data-u-sized": "", "data-u-density": "compact" }, "1.16", 1.16]);
  assert.equal(kept.get("pill.appearance.device"), '{"fontScale":116,"density":"compact"}');
  assert.ok(kept.has("pill.appearance.boot"));
  fromOther("pill.appearance.device", '{"readingWidth":"wide"}');
  await settle();
  assert.deepEqual([said(), style.size, S.device().readingWidth, metrics().width], [{ "data-u-width": "wide" }, 0, "wide", "wide"]);
  fromOther("pill.appearance.device", null);
  assert.deepEqual(said(), {});
});

test("motion: the choice reaches script at once, told once", () => {
  const log = [];
  const stop = onMotion((less) => log.push(less));
  S.changeDevice({ motion: "reduced" });
  assert.equal(lessMotion(), true);
  S.changeDevice({ density: "compact" });
  S.changeDevice({ motion: "full" });
  assert.deepEqual(log, [true, false]);
  stop();
  S.changeDevice({ motion: "reduced" });
  assert.equal(log.length, 2);
});

test("with no hub joined a palette is drawn and held here: its sheet, the title bar, the Terminal unless it is told not to", async () => {
  await S.changeAppearance({ theme: "nord", accent: "rose" });
  assert.equal(activePalette().id, "nord");
  assert.equal(meta.content, "#2E3440");
  assert.match(head[0].textContent, /--u-ground:#2E3440/);
  assert.equal(attrs.get("data-u-theme"), "nord");
  const was = attrs.get("data-u-look");
  await S.changeAppearance({ terminal_sync: false });
  assert.deepEqual([activePalette().id, activeTerminalPalette().id], ["nord", "pill"]);
  await S.changeAppearance({ theme: "gruvbox", terminal_sync: null });
  assert.notEqual(attrs.get("data-u-look"), was, "what watches the root sees another palette");
  assert.equal(activeTerminalPalette().id, "gruvbox");
  await S.changeAppearance({ theme: null, accent: null });
  assert.deepEqual([head.length, meta.content, attrs.has("data-u-look"), kept.has("pill.appearance.boot")], [0, "#121311", false, false]);
});

/** A hub as an adapter reads it. */
function hub({ offered = true, prefs, refuse = false } = {}) {
  const [on, setOn] = createSignal(offered, { ownedWrite: true });
  const [row, setRow] = createSignal(prefs, { ownedWrite: true });
  const sent = [];
  return { sent, setOn, setRow, refuse: (v) => (refuse = v), offered: on, prefs: row, save: async (p) => { sent.push(p); await null; if (refuse) throw new Error("refused"); } };
}

test("joined: the hub's choices are drawn, a change is drawn at once and sent as a patch, another device's change follows", async () => {
  const h = hub({ prefs: { theme: "dracula", accent: "teal", future_field: 1 } });
  const leave = S.connectAppearance(h);
  await settle();
  assert.deepEqual([activePalette().id, S.synced()], ["dracula", { theme: "dracula", accent: "teal" }]);
  assert.deepEqual(h.sent, [], "reading sends nothing");
  const going = S.changeAppearance({ theme: "one", accent: null });
  assert.equal(activePalette().id, "one", "at once");
  await going;
  assert.deepEqual(h.sent, [{ theme: "one", accent: null }]);
  h.setRow({ theme: "github" });
  await settle();
  assert.equal(activePalette().id, "github");
  leave();
});

test("joined: a change the hub refuses goes back, and says so to its caller; a later one is not undone by it", async () => {
  const h = hub({ prefs: { theme: "nord" } });
  const leave = S.connectAppearance(h);
  await settle();
  h.refuse(true);
  await assert.rejects(S.changeAppearance({ theme: "one" }), /refused/);
  assert.equal(activePalette().id, "nord");
  const first = S.changeAppearance({ theme: "one" });
  h.refuse(false);
  const second = S.changeAppearance({ theme: "dracula" });
  await Promise.allSettled([first, second]);
  assert.equal(activePalette().id, "dracula");
  leave();
});

test("a hub that does not offer it: the page at its defaults, nothing sent; one not yet heard from keeps what was known", async () => {
  await S.changeAppearance({ theme: "nord" });
  S.changeDevice({ fontScale: 125 });
  const h = hub({ offered: null });
  const leave = S.connectAppearance(h);
  await settle();
  assert.equal(activePalette().id, "nord", "a reload before the hub answers");
  assert.equal(S.appearanceOffered(), null);
  h.setOn(false);
  await settle();
  assert.deepEqual([activePalette().id, said(), style.size, head.length], ["pill", {}, 0, 0]);
  await S.changeAppearance({ theme: "one" });
  assert.deepEqual([h.sent, activePalette().id], [[], "pill"]);
  h.setOn(true);
  h.setRow({ theme: "nord" });
  await settle();
  assert.deepEqual([activePalette().id, style.get("--u-scale")], ["nord", "1.25"], "back with a hub that does, this device's own with it");
  leave();
});

test("joined: a record with no choices in it is a reset made on another device; one not here yet keeps what was known", async (t) => {
  const h = hub({ prefs: { theme: "nord", accent: "rose" } });
  // As an app joins it: the record says what it holds, or null; no record says undefined.
  const [record, setRecord] = createSignal(undefined, { ownedWrite: true });
  const leave = S.connectAppearance({ ...h, prefs: () => (record() ? (record().appearance ?? null) : undefined) });
  t.after(leave);
  setRecord({ appearance: { theme: "nord", accent: "rose" } });
  await settle();
  assert.equal(activePalette().id, "nord");
  assert.ok(kept.has("pill.appearance.synced"));
  setRecord(undefined);
  await settle();
  assert.equal(activePalette().id, "nord", "not here yet: a reload never drops the look");
  setRecord({ name: "x" });
  await settle();
  assert.deepEqual([activePalette().id, S.synced(), said(), head.length], ["pill", {}, {}, 0]);
  assert.deepEqual([kept.has("pill.appearance.synced"), kept.has("pill.appearance.boot")], [false, false], "nor does the next start draw it");
  setRecord({ appearance: { theme: "nord" } });
  await settle();
  setRecord({ appearance: {} });
  await settle();
  assert.equal(activePalette().id, "pill");
});

/** The member's choices once Solid has flushed what was written. */
const held = () => {
  flush();
  return S.synced();
};

test("joined: changes refused close together all go back to what the hub holds; one it took between them stays", async (t) => {
  const answers = [];
  const [row, setRow] = createSignal({ theme: "nord" }, { ownedWrite: true });
  const leave = S.connectAppearance({ offered: () => true, prefs: row, save: () => new Promise((yes, no) => answers.push({ yes, no: () => no(new Error("refused")) })) });
  t.after(leave);
  await settle();
  const both = Promise.allSettled([S.changeAppearance({ theme: "one" }), S.changeAppearance({ accent: "rose" })]);
  assert.deepEqual(held(), { theme: "one", accent: "rose" });
  await new Promise((r) => setTimeout(r, 0));
  for (const a of answers.splice(0)) a.no();
  assert.deepEqual((await both).map((r) => r.status), ["rejected", "rejected"], "each caller hears of its own");
  await settle();
  assert.deepEqual([held(), activePalette().id, JSON.parse(kept.get("pill.appearance.synced"))], [{ theme: "nord" }, "nord", { theme: "nord" }]);
  // The first refused after the second was sent, in either order of answers: only its own field goes back.
  for (const order of [[0, 1], [1, 0]]) {
    const two = Promise.allSettled([S.changeAppearance({ theme: "one" }), S.changeAppearance({ accent: "rose" })]);
    for (const i of order) {
      if (i === 0) answers[0].no();
      else answers[1].yes();
      await new Promise((r) => setTimeout(r, 0));
    }
    await two;
    answers.length = 0;
    await settle();
    assert.deepEqual(held(), { theme: "nord", accent: "rose" });
    setRow({ theme: "nord", accent: "rose" });
    await settle();
    setRow({ theme: "nord" });
    await settle();
  }
  // Two of one field, the later answered first: the later stands.
  const twice = [S.changeAppearance({ theme: "one" }), S.changeAppearance({ theme: "dracula" })];
  answers[1].yes();
  await new Promise((r) => setTimeout(r, 0));
  answers[0].yes();
  await Promise.all(twice);
  assert.equal(activePalette().id, "dracula");
  // The hub's word on another field while a change is on its way: both are drawn.
  answers.length = 0;
  const one = Promise.allSettled([S.changeAppearance({ accent: "teal" })]);
  setRow({ theme: "github" });
  await settle();
  assert.deepEqual(held(), { theme: "github", accent: "teal" });
  answers[0].no();
  await one;
  assert.deepEqual(held(), { theme: "github" });
  // The hub's record ahead of its answer, and another device's choice after it: the late answer changes nothing.
  answers.length = 0;
  const slow = S.changeAppearance({ theme: "one" });
  setRow({ theme: "one" });
  await settle();
  setRow({ theme: "nord" });
  await settle();
  answers[0].yes();
  await slow;
  assert.deepEqual(held(), { theme: "nord" });
  // Signed out with one on its way: its answer is nothing to the next member.
  answers.length = 0;
  const late = Promise.allSettled([S.changeAppearance({ theme: "one" })]);
  S.forgetAppearance();
  answers[0].no();
  assert.deepEqual(await late, [{ status: "fulfilled", value: false }]);
  assert.deepEqual(held(), {});
});

test("a hub that does not offer it: a change is neither drawn, sent nor kept, and what draws itself is at its defaults too", async (t) => {
  await S.changeAppearance({ theme: "nord", accent: "rose", code_font: "fira_code" });
  S.changeDevice({ fontScale: 125 });
  const before = kept.get("pill.appearance.synced");
  // As the Terminal follows its typeface.
  const faces = [];
  const stop = createRoot((dispose) => {
    createEffect(() => S.prefsInForce().code_font, (f) => void faces.push(f));
    return dispose;
  });
  const h = hub({ offered: false });
  const leave = S.connectAppearance(h);
  t.after(leave);
  await settle();
  assert.deepEqual([S.prefsInForce(), S.deviceInForce()], [{}, { fontScale: 100, readingScale: null, codeScale: null, density: "default", readingWidth: "default", motion: "system" }]);
  assert.deepEqual([S.synced().accent, S.device().fontScale], ["rose", 125], "kept, for a hub that does");
  await S.changeAppearance({ theme: "one", accent: null });
  assert.deepEqual([h.sent, S.synced().theme, kept.get("pill.appearance.synced")], [[], "nord", before]);
  h.setOn(true);
  await settle();
  assert.deepEqual([activePalette().id, S.prefsInForce().accent, S.deviceInForce().fontScale], ["nord", "rose", 125]);
  assert.deepEqual(faces, ["fira_code", undefined, "fira_code"], "told as it goes and as it comes back");
  stop();
  for (const f of ["views/ViewScreen.tsx", "terminal/TerminalScreen.tsx", "terminal/TerminalView.tsx"]) {
    const names = /import \{([^}]*)\} from "\.\.\/appearance\/store"/.exec(readFileSync(join(SRC, f), "utf8"))[1];
    assert.doesNotMatch(names, /\b(?:device|synced)\b/, `${f} draws what is in force, not what is kept`);
  }
});

test("what was sent to one hub never follows the member to the next: left, switched or signed out", async (t) => {
  const answers = [];
  const slow = (prefs) => ({ offered: () => true, prefs: () => prefs, save: () => new Promise((yes, no) => answers.push({ yes, no: () => no(new Error("refused")) })) });
  const first = S.connectAppearance(slow({ theme: "nord" }));
  await settle();
  const a = Promise.allSettled([S.changeAppearance({ theme: "one", accent: "rose" })]);
  assert.deepEqual(held(), { theme: "one", accent: "rose" });
  first();
  assert.deepEqual([held(), S.appearanceOffered()], [{ theme: "nord" }, null], "what the hub last said, and no answer waited on");
  const second = S.connectAppearance(slow({ theme: "github" }));
  t.after(second);
  await settle();
  assert.deepEqual(held(), { theme: "github" });
  answers[0].yes();
  await a;
  await settle();
  assert.deepEqual(held(), { theme: "github" }, "the first hub's answer, come late, changes nothing on the second");
  // The same screen, its line now to another hub.
  const b = Promise.allSettled([S.changeAppearance({ accent: "teal" })]);
  S.dropUnanswered();
  assert.deepEqual(held(), { theme: "github" });
  answers[1].no();
  assert.deepEqual((await b)[0], { status: "fulfilled", value: false }, "refused late by a hub left behind: no news here, so nothing is said");
  assert.deepEqual(held(), { theme: "github" });
});

test("before the hub has said it offers the choices nothing is sent or drawn; one that does not is remembered for the next start", async (t) => {
  await S.changeAppearance({ theme: "nord" });
  const h = hub({ offered: null });
  const leave = S.connectAppearance(h);
  t.after(leave);
  await settle();
  await S.changeAppearance({ theme: "one" });
  assert.deepEqual([h.sent, activePalette().id], [[], "nord"]);
  h.setOn(false);
  await settle();
  assert.deepEqual([kept.get(S.OFF_KEY), activePalette().id, kept.has("pill.appearance.boot")], ["1", "pill", false]);
  // The next start: another copy of the store over the same storage, before any hub has answered.
  const { pathToFileURL } = await import("node:url");
  const again = await import(`${pathToFileURL(join(SRC, "appearance/store.ts")).href}?again`);
  const listening = heard.storage.length;
  again.startAppearance();
  heard.storage.length = listening;
  assert.deepEqual([again.prefsInForce(), activePalette().id, said()], [{}, "pill", {}], "no flash of what was kept");
  // Its line down again says nothing new.
  h.setOn(null);
  await settle();
  assert.equal(activePalette().id, "pill");
  h.setOn(true);
  h.setRow({ theme: "nord" });
  await settle();
  assert.deepEqual([kept.has(S.OFF_KEY), activePalette().id], [false, "nord"]);
});

test("a hub that offers the choices is remembered: started with it out of reach they have their page, and nothing synced is sent", async (t) => {
  const h = hub({ offered: true, prefs: { theme: "nord" } });
  const leave = S.connectAppearance(h);
  await settle();
  assert.deepEqual([S.appearanceOffered(), S.appearanceListed(), kept.get(S.ON_KEY)], [true, true, "1"]);
  leave();
  // The next start, its hub out of reach.
  const { pathToFileURL } = await import("node:url");
  const again = await import(`${pathToFileURL(join(SRC, "appearance/store.ts")).href}?offline`);
  const far = hub({ offered: null });
  t.after(again.connectAppearance(far));
  await settle();
  assert.deepEqual([again.appearanceOffered(), again.appearanceListed(), again.synced().theme], [null, true, "nord"]);
  assert.equal(await again.changeAppearance({ theme: "one" }), false);
  again.changeDevice({ density: "compact" });
  await settle();
  assert.deepEqual([far.sent, again.synced().theme, again.device().density], [[], "nord", "compact"], "this device's half alone");
  far.setOn(true);
  far.setRow({ theme: "nord" });
  await settle();
  assert.equal(await again.changeAppearance({ theme: "one" }), true);
  assert.deepEqual(far.sent, [{ theme: "one" }]);
  // One that does not offer them takes the page away, and the start after it has none.
  far.setOn(false);
  await settle();
  assert.deepEqual([again.appearanceListed(), kept.has(S.ON_KEY), kept.get(S.OFF_KEY)], [false, false, "1"]);
  far.setOn(true);
  await settle();
  again.changeDevice({ density: "default" });
  // Another member's sign-in here starts with none known.
  S.forgetAppearance();
  assert.equal(kept.has(S.ON_KEY), false);
});

test("Wrap long lines makes code taller: what measured the page's sizes measures again", async () => {
  const at = metrics().revision;
  await S.changeAppearance({ code_wrap: true });
  assert.deepEqual([metrics().wrap, metrics().revision], [true, at + 1]);
  await S.changeAppearance({ code_wrap: null });
  assert.deepEqual([metrics().wrap, metrics().revision], [false, at + 2]);
});

test("a signal moves with the sizes, and only with them; a storage event where storage is refused throws nothing", async () => {
  const at = sizesDrawn();
  await S.changeAppearance({ theme: "nord" });
  await settle();
  assert.equal(sizesDrawn(), at);
  fromOther("pill.appearance.device", '{"readingWidth":"wide"}');
  await settle();
  assert.deepEqual([sizesDrawn() > at, sizesDrawn()], [true, metrics().revision]);
  Object.defineProperty(globalThis, "localStorage", { configurable: true, get() { throw new Error("denied"); } });
  try {
    for (const f of heard.storage) f({ key: null, newValue: null, storageArea: null });
  } finally {
    Object.defineProperty(globalThis, "localStorage", { configurable: true, writable: true, value: localStorage });
  }
  assert.equal(activePalette().id, "nord");
});

test("a theme of the member's own, edited in place, is another palette to what drew with it; deleted, Pill Default", async () => {
  const { paletteKey } = await load("appearance/active.ts");
  const half = { ground: "#101010", panel: "#1C1C1C", control: "#282828", text: "#EEEEEE", text_muted: "#AAAAAA" };
  const mine = (panel) => ({ id: "mine", name: "Mine", dark: { ...half, panel }, light: { ground: "#FFFFFF", panel: "#EEEEEE", control: "#FFFFFF", text: "#111111", text_muted: "#555555" } });
  await S.changeAppearance({ theme: "custom:mine", custom_themes: [mine("#1C1C1C")] });
  await settle();
  const was = paletteKey();
  assert.match(was, /^custom-/);
  assert.equal(attrs.get("data-u-theme"), "custom");
  await S.changeAppearance({ custom_themes: [mine("#222222")] });
  await settle();
  assert.notEqual(paletteKey(), was);
  await S.changeAppearance({ custom_themes: [] });
  assert.equal(activePalette().id, "pill");
});
