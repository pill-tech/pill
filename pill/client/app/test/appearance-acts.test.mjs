// What Appearance's screens do (src/settings/appearance/acts.ts), over a hub that can be slow, refuse, or go: a theme
// saved never takes another's place, a refusal is said once and nothing is said to be done that was not, what one hub
// answers late is no news on the next, and with the hub out of reach this device's half alone is changed.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { load } from "./appearance-lib.mjs";

const kept = new Map();
Object.assign(globalThis, {
  localStorage: { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) },
  location: { search: "" },
  __up: [],
  requestAnimationFrame: (f) => setTimeout(f, 0),
});
const bare = () => ({ dataset: {}, style: { setProperty() {}, removeProperty() {}, getPropertyValue: () => "" }, getAttribute: () => null, setAttribute() {}, removeAttribute() {}, toggleAttribute() {}, remove() {}, append() {} });
globalThis.document = { documentElement: bare(), head: bare(), createElement: bare, getElementById: () => null, querySelectorAll: () => [] };
globalThis.window = { addEventListener() {}, matchMedia: () => ({ matches: false, addEventListener() {} }) };
/** The toasts up now, as the real one keeps them, and the Terminal's own zoom, with no page. */
const js = (code) => ({ url: `data:text/javascript,${encodeURIComponent(code)}`, format: "module", shortCircuit: true });
registerHooks({
  resolve: (name, at, next) => {
    if (name === "../../kit/Toast") return js(`let n = 0; export const toast = (o) => { const id = "t" + ++n; __up.push({ id, ...o }); return id; }; export const dismissToast = (id) => { const i = __up.findIndex((t) => t.id === id); if (i >= 0) __up.splice(i, 1); }; export const isToastOpen = (id) => __up.some((t) => t.id === id); export const updateToast = (id, patch) => { Object.assign(__up.find((t) => t.id === id), patch); return id; };`);
    if (name === "../../terminal/theme") return js("export const keptFontPct = () => null; export const keepFontPct = () => {};");
    return next(name, at);
  },
});
const { createSignal, flush } = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
const S = await load("appearance/store.ts");
const D = await load("appearance/drafts.ts");
const R = await load("appearance/themeRows.ts");
const A = await load("settings/appearance/acts.ts");

const settle = async () => {
  flush();
  await new Promise((r) => setTimeout(r, 0));
  flush();
};
const up = () => __up.map((t) => t.text);
const theme = (id, name = id) => ({ id, ...R.startFrom("nord", name) });
/** A hub that answers when it is told to. */
function join(prefs) {
  const [offered, setOffered] = createSignal(true, { ownedWrite: true });
  const [row, setRow] = createSignal(prefs, { ownedWrite: true });
  const sent = [];
  const leave = S.connectAppearance({ offered, prefs: row, save: (patch) => new Promise((yes, no) => sent.push({ patch, yes, no: () => no(new Error("refused")) })) });
  return { sent, setOffered, setRow, leave };
}
beforeEach(async () => {
  S.forgetAppearance();
  __up.length = 0;
  await settle();
});

test("a theme deleted elsewhere is saved again while there is room, never in the place of another", async (t) => {
  const sixteen = Array.from({ length: 16 }, (_, i) => theme(`t${i}`));
  const h = join({ custom_themes: sixteen });
  t.after(h.leave);
  await settle();
  const draft = R.startFrom("one", "Gone meanwhile");
  D.putDraft("gone", draft);
  assert.equal(A.saveTheme("gone", draft), false);
  assert.deepEqual([h.sent, up(), D.draftNow("gone")], [[], ["16 of 16 themes"], draft], "refused as a new one is, the draft kept");
  // One of the list is written over as it was.
  assert.equal(A.saveTheme("t3", draft), true);
  assert.deepEqual([h.sent[0].patch.custom_themes.length, h.sent[0].patch.custom_themes[3].name], [16, "Gone meanwhile"]);
  h.sent[0].yes();
  await settle();
  h.setRow({ custom_themes: sixteen.slice(1) });
  await settle();
  assert.equal(A.saveTheme("gone", draft), true);
  assert.deepEqual(h.sent[1].patch.custom_themes.map((x) => x.id), ["gone", ...sixteen.slice(1).map((x) => x.id)]);
});

test("a delete or a reset the hub refuses is said once, and never said to be done", async (t) => {
  const h = join({ theme: "custom:mine", accent: "teal", custom_themes: [theme("mine", "Mine")] });
  t.after(h.leave);
  await settle();
  const draft = R.startFrom("one", "Mine");
  D.putDraft("mine", draft);
  A.deleteTheme("mine");
  assert.deepEqual([up(), D.draftNow("mine")], [["Mine deleted"], null], "at once");
  h.sent[0].no();
  await settle();
  assert.deepEqual([up(), D.draftNow("mine"), S.synced().theme], [["Not saved"], draft, "custom:mine"]);
  __up.length = 0;
  A.resetSynced();
  h.sent[1].no();
  await settle();
  assert.deepEqual([up(), S.synced().accent], [["Not saved"], "teal"]);
  __up.length = 0;
  A.resetSynced();
  h.sent[2].yes();
  await settle();
  assert.deepEqual(up(), ["Reset on all your devices"]);
});

test("Reset appearance the hub refuses: this device's half stays reset and is all that is said, with its own Undo", async (t) => {
  const h = join({ theme: "nord", accent: "teal" });
  t.after(h.leave);
  await settle();
  const start = async () => {
    __up.length = 0;
    S.changeDevice({ density: "compact" });
    await settle();
    A.resetAll();
    await settle();
    assert.deepEqual([up(), S.device().density, S.synced().accent], [["Appearance reset"], "default", undefined], "at once");
  };
  await start();
  h.sent[0].no();
  await settle();
  assert.deepEqual([up().sort(), S.device().density, S.synced().accent], [["Not saved", "Reset on this device"], "default", "teal"]);
  __up.find((x) => x.text === "Reset on this device").actions[0].run();
  await settle();
  assert.deepEqual([S.device().density, h.sent.length], ["compact", 1], "Undo is of what was reset, and sends nothing");
  // Undone before the hub answered: nothing was reset, so nothing says so.
  await start();
  __up.pop().actions[0].run();
  h.sent[1].no();
  h.sent[2].yes();
  await settle();
  assert.deepEqual([up(), S.device().density], [["Not saved"], "compact"]);
  // Taken: it stays as it was said.
  await start();
  h.sent[3].yes();
  await settle();
  assert.deepEqual(up(), ["Appearance reset"]);
});

test("Duplicate copies a theme as it is saved, and one deleted elsewhere as the builder has it", async (t) => {
  const h = join({ custom_themes: [theme("mine", "Mine")] });
  t.after(h.leave);
  await settle();
  const open = R.startFrom("dracula", "Mine");
  A.duplicateTheme("mine", open);
  assert.deepEqual(h.sent[0].patch.custom_themes.map((x) => [x.name, x.base]), [["Mine copy", "nord"], ["Mine", "nord"]]);
  h.sent[0].yes();
  await settle();
  h.setRow({ custom_themes: [theme("other", "Other")] });
  await settle();
  A.duplicateTheme("mine", open);
  assert.deepEqual(h.sent[1].patch.custom_themes.map((x) => [x.id, x.name, x.base]), [["mine-copy", "Mine copy", "dracula"], ["other", "Other", "nord"]]);
  A.duplicateTheme("mine");
  assert.equal(h.sent.length, 2, "with nothing open there is nothing to copy");
});

test("the hub changed or signed out of with a save on its way: its late refusal says nothing on the next", async (t) => {
  const first = join({ theme: "nord" });
  await settle();
  const draft = R.startFrom("one", "Mine");
  D.putDraft(D.NEW, draft);
  assert.equal(A.saveTheme(D.NEW, draft), true);
  S.dropUnanswered();
  first.sent[0].no();
  await settle();
  assert.deepEqual([up(), D.draftNow(D.NEW)], [[], draft], "nothing said, and the theme is a draft again");
  // Signed out: nor is the draft put back, as it was theirs.
  assert.equal(A.saveTheme(D.NEW, draft), true);
  S.forgetAppearance();
  first.sent[1].no();
  await settle();
  assert.deepEqual([up(), D.draftNow(D.NEW), kept.has("pill.appearance.drafts")], [[], null, false]);
  first.leave();
});

test("a save as the hub stops offering the choices: said, the draft and the page stay; a reset takes this device's half alone", async (t) => {
  const h = join({ theme: "nord" });
  t.after(h.leave);
  await settle();
  const draft = R.startFrom("one", "Mine");
  D.putDraft(D.NEW, draft);
  h.setOffered(null);
  await settle();
  assert.equal(A.syncedLive(), false);
  assert.equal(A.saveTheme(D.NEW, draft), false, "false keeps the builder open");
  assert.deepEqual([h.sent, up(), D.draftNow(D.NEW)], [[], ["Not saved"], draft]);
  __up.length = 0;
  A.deleteTheme("mine");
  assert.deepEqual(up(), ["Not saved"]);
  __up.length = 0;
  S.changeDevice({ density: "compact" });
  await settle();
  A.resetAll();
  assert.deepEqual([h.sent, up(), S.synced().theme], [[], ["Reset on this device"], "nord"]);
  await settle();
  assert.equal(S.device().density, "default");
  __up[0].actions[0].run();
  await settle();
  assert.equal(S.device().density, "compact");
});
