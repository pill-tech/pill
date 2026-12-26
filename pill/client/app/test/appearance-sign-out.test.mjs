// Signing this device out (src/shell/leave.ts), however it is asked: from Settings, the setup guide or the desktop app's
// disconnect. The member's Appearance choices and the themes they were making go with them, in storage and on the page;
// this device's own stay. With the real sign-out (`signOutHere`), the real choices and the real drafts.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { load } from "./appearance-lib.mjs";

const kept = new Map();
const localStorage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k), key: (i) => [...kept.keys()][i] ?? null, get length() { return kept.size; } };
const bare = () => ({ dataset: {}, style: { setProperty() {}, removeProperty() {}, getPropertyValue: () => "" }, getAttribute: () => null, setAttribute() {}, removeAttribute() {}, toggleAttribute() {}, remove() {}, append() {} });
Object.assign(globalThis, {
  localStorage,
  location: { search: "", reload: () => globalThis.__did.push("reload") },
  requestAnimationFrame: (f) => setTimeout(f, 0),
  document: { documentElement: bare(), head: bare(), createElement: bare, getElementById: () => null, querySelectorAll: () => [] },
  __did: [],
});
globalThis.window = { addEventListener() {}, matchMedia: () => ({ matches: false, addEventListener() {} }) };
const js = (code) => ({ url: `data:text/javascript,${encodeURIComponent(code)}`, format: "module", shortCircuit: true });
/** What signs out with it and is not looked at here: each says it was asked. */
const REST = {
  "../drafts": 'export const clearAllDrafts = () => __did.push("drafts");',
  "../pictures": 'export const forgetPictures = () => __did.push("pictures");',
  "../platform": "export const getPlatform = () => null;",
  "../search/frecency": 'export const clearAllFrecency = () => __did.push("recent");',
  "../sync": 'export const send = (name) => (__did.push(name), { answer: Promise.resolve({ ok: true }) }); export const status = () => ({ device: "dev_1" }); export const stopForSignOut = () => ({ name: "" });',
};
registerHooks({ resolve: (name, at, next) => (at.parentURL?.endsWith("/src/shell/leave.ts") && REST[name] ? js(REST[name]) : next(name, at)) });
const { createSignal, flush } = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
const S = await load("appearance/store.ts");
const D = await load("appearance/drafts.ts");
const R = await load("appearance/themeRows.ts");
const L = await load("shell/leave.ts");
const K = await load("shell/link.ts");

const settle = async () => {
  flush();
  await new Promise((r) => setTimeout(r, 0));
  flush();
};
let left = () => {};
beforeEach(async () => {
  left();
  S.forgetAppearance();
  __did.length = 0;
  kept.clear();
  kept.set("pill.hub", JSON.stringify({ url: "/feed", token: "t" }));
  // The sign-in this screen started with, as the app notes it: another tab's is never let go of.
  K.resetHubForTest();
  K.noteKeptHub();
  const [prefs] = createSignal({ theme: "nord", accent: "teal" }, { ownedWrite: true });
  left = S.connectAppearance({ offered: () => true, prefs, save: async () => {} });
  S.changeDevice({ density: "compact" });
  D.putDraft(D.NEW, R.startFrom("one", "Mine"));
  await settle();
  assert.deepEqual([S.synced().theme, D.draftOf(D.NEW)?.name, ["synced", "drafts", "device"].map((k) => kept.has(`pill.appearance.${k}`))], ["nord", "Mine", [true, true, true]], "there is something to clear");
});

for (const [who, leave] of [["Settings and the setup guide", () => L.signOutThisDevice()], ["a hub that has said it already", () => L.signOutThisDevice({ told: true })], ["the desktop app's disconnect", () => L.leaveOther()]])
  test(`${who}: the theme and the drafts are not the next member's; this device's own choices stay`, async () => {
    await leave();
    await settle();
    assert.deepEqual([S.synced(), D.draftOf(D.NEW), D.draftNow(D.NEW)], [{}, null, null], "on the page");
    assert.deepEqual(["synced", "drafts", "on"].filter((k) => kept.has(`pill.appearance.${k}`)), [], "in storage");
    assert.equal(kept.has("pill.hub"), false);
    assert.deepEqual([S.device().density, JSON.parse(kept.get("pill.appearance.device"))], ["compact", { density: "compact" }]);
    for (const what of ["drafts", "pictures", "recent", "reload"]) assert.ok(__did.includes(what), what);
  });
