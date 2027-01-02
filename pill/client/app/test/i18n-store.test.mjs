// The app's language as the app holds it (src/i18n/store.ts), with a page small enough to hold here: English until the
// hub offers more; a switch drawn in one step once its words are in, the row it was chosen on kept in place and in focus;
// the choice sent after, and all of it taken back where the words do not come or the hub refuses.

import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { load } from "./appearance-lib.mjs";

const kept = new Map();
const heard = {};
const attrs = new Map([["lang", "en"]]);
/** What happened to the page, in order. */
const log = [];
const root = {
  dataset: {},
  getAttribute: (k) => attrs.get(k) ?? null,
  setAttribute: (k, v) => void (attrs.set(k, v), k === "lang" && log.push(`lang ${v}`)),
  removeAttribute: (k) => void attrs.delete(k),
  toggleAttribute: (k, on) => void (on ? attrs.set(k, "") : attrs.delete(k), k === "data-u-swap" && log.push(on ? "still" : "moves")),
  style: { getPropertyValue: () => "", setProperty() {}, removeProperty() {} },
};
const nav = { languages: ["en-US"] };
Object.defineProperty(globalThis, "navigator", { value: nav, configurable: true });
Object.assign(globalThis, {
  document: { documentElement: root, activeElement: null, body: { offsetHeight: 0 } },
  localStorage: { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, String(v)), removeItem: (k) => void kept.delete(k) },
  requestAnimationFrame: (f) => setTimeout(f, 0),
  getComputedStyle: (el) => ({ overflowY: el.scrolls ? "auto" : "visible" }),
});
globalThis.window = { addEventListener: (k, f) => (heard[k] ??= []).push(f) };

/** The integrations' names, fetched as they are unless the test says otherwise. */
globalThis.__said = (file) => file();
/** The Chinese chunks, each let in or failed by the test. */
globalThis.__chunks = { asked: [], fail: new Set(), gate: null };
registerHooks({
  load: (url, ctx, next) => {
    const got = next(url, ctx);
    if (url.endsWith("/settings/integrations/integrationSaid.ts")) return { ...got, source: String(got.source).replace(/\(\) => (import\("\.\/said\/zh-\w+"\))/g, "() => __said(() => $1)") };
    if (!url.endsWith("/i18n/catalogs.ts")) return got;
    // As written, but the fetch itself goes by the test's word first.
    const source = String(got.source).replace(/\(\) => import\("(\.\/catalogs\/(zh-\w+)\/index)"\)/g, (_, spec, l) => `() => { __chunks.asked.push("${l}"); return Promise.resolve(__chunks.gate).then(() => { if (__chunks.fail.has("${l}")) throw new TypeError("Failed to fetch dynamically imported module: https://x.test/assets/i18n-${l}-AbCd1234.js"); return import("${spec}"); }); }`);
    return { ...got, source };
  },
});

const { createEffect, createRoot, createSignal, flush } = await import(import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));
const S = await load("i18n/store.ts");
const C = await load("i18n/catalogs.ts");
await load("i18n/catalogs/en/settings.ts");
await load("i18n/catalogs/en/boot.ts");
const { t, tIn, formatLocaleLabel } = await load("i18n/t.ts");
const { ago } = await load("kit/say.ts");

const settle = async () => {
  for (let i = 0; i < 6; i++) {
    flush();
    await new Promise((r) => setTimeout(r, 1));
  }
};
const [offered, setOffered] = createSignal(null, { ownedWrite: true });
const [row, setRow] = createSignal(undefined, { ownedWrite: true });
const sent = [];
let answer = async () => {};
/** The words as they are drawn, each time they are. */
const drawn = [];
createRoot(() => createEffect(() => `${t("settings.language.name")} ${S.activeLocale()}`, (now) => void (drawn.push(now), log.push(`drawn ${now}`))));

let leave = () => {};
beforeEach(async () => {
  leave();
  S.forgetLocale();
  nav.languages = ["en-US"];
  setOffered(false);
  setRow(undefined);
  answer = async () => {};
  leave = S.connectLocale({ offered, pref: row, save: async (pref) => { sent.push(pref); const was = row(); setRow(pref); flush(); try { await answer(pref); } catch (e) { setRow(was); throw e; } } });
  await settle();
  sent.length = drawn.length = log.length = __chunks.asked.length = 0;
  __chunks.fail.clear();
  __chunks.gate = null;
  kept.clear();
});
const offer = async (pref = null) => (setOffered(true), setRow(pref), settle());

test("a hub that does not offer it: English, on a Chinese device and whatever the row says; nothing is sent or fetched", async () => {
  nav.languages = ["zh-CN"];
  setRow("zh-TW");
  await settle();
  assert.deepEqual([S.activeLocale(), attrs.get("lang"), t("settings.language.name")], ["en", "en", "Language"]);
  assert.equal(await S.setLocalePref("zh-CN"), false);
  await settle();
  assert.deepEqual([sent, __chunks.asked, kept.has(S.ENABLED_KEY), S.activeLocale()], [[], [], false, "en"]);
});

test("a choice whose words do not come changes nothing and sends nothing; until then the page is whole in the old language", async () => {
  await offer("en");
  assert.equal(C.catalogIn("zh-CN"), false, "this runs before anything fetched them");
  drawn.length = log.length = 0;
  let open;
  __chunks.gate = new Promise((r) => (open = r));
  __chunks.fail.add("zh-CN");
  const tried = S.setLocalePref("zh-CN");
  await settle();
  assert.deepEqual([S.switching(), S.activeLocale(), S.localePref(), log, sent], [true, "en", "en", [], []], "on its way");
  open();
  assert.equal(await tried, false);
  await settle();
  assert.deepEqual([S.switching(), S.activeLocale(), S.localePref(), kept.get(S.SYNCED_KEY), log, drawn, sent], [false, "en", "en", "en", [], [], []]);
  await S.setLocalePref("zh-CN");
  assert.deepEqual(__chunks.asked, ["zh-CN", "zh-CN"], "asked for anew the next time");
  // The same from another device: the choice is known, the page stays as it was.
  const warned = console.warn;
  console.warn = () => {};
  try {
    setRow("zh-CN");
    await settle();
  } finally {
    console.warn = warned;
  }
  assert.deepEqual([S.localePref(), S.activeLocale(), attrs.get("lang")], ["zh-CN", "en", "en"]);
  // The row then says the language the page is in, so the one chosen can be chosen again, which asks for its words anew.
  assert.equal(S.wordsMissing(), true);
  assert.equal(await S.setLocalePref("zh-CN"), false);
  assert.deepEqual([S.wordsMissing(), __chunks.asked.length], [true, 4]);
  setRow("en");
  await settle();
  assert.equal(S.wordsMissing(), false, "the page is in the language chosen");
});

test("English chosen where a language's words did not come lets go of it: saved, kept for the next start, and no longer missing", async () => {
  await offer("en");
  __chunks.fail.add("zh-TW");
  const warned = console.warn;
  console.warn = () => {};
  try {
    setRow("zh-TW");
    await settle();
  } finally {
    console.warn = warned;
  }
  assert.deepEqual([S.wordsMissing(), S.localePref(), S.activeLocale(), kept.get(S.SYNCED_KEY)], [true, "zh-TW", "en", "zh-TW"]);
  const asked = __chunks.asked.length;
  assert.equal(await S.setLocalePref("en"), true);
  await settle();
  assert.deepEqual([S.wordsMissing(), S.localePref(), S.activeLocale(), kept.get(S.SYNCED_KEY), row(), sent], [false, "en", "en", "en", "en", ["en"]]);
  assert.equal(__chunks.asked.length, asked, "nothing more of it is fetched");
});

test("a page in English fetches no Chinese until a pointer comes near, and then each once", async () => {
  await offer("en");
  assert.deepEqual(__chunks.asked, []);
  S.preloadLocales();
  S.preloadLocales();
  assert.deepEqual([...__chunks.asked].sort(), ["zh-CN", "zh-TW"]);
  await settle();
  S.preloadLocales();
  assert.equal(__chunks.asked.length, 2);
  assert.equal(S.activeLocale(), "en", "fetched is not chosen");
});

test("System follows the device, and another language chosen on the device is followed at once", async () => {
  nav.languages = ["zh-HK", "en"];
  await offer(null);
  assert.deepEqual([S.localePref(), S.activeLocale(), attrs.get("lang")], ["auto", "zh-TW", "zh-Hant"]);
  assert.deepEqual([kept.get(S.ENABLED_KEY), kept.has(S.SYNCED_KEY)], ["1", false], "System is no choice kept");
  nav.languages = ["zh-CN"];
  S.startLocale();
  for (const f of heard.languagechange) f();
  await settle();
  assert.equal(attrs.get("lang"), "zh-Hans");
  setRow("en");
  await settle();
  for (const f of heard.languagechange) f();
  await settle();
  assert.equal(S.activeLocale(), "en", "one chosen is not the device's to change");
});

test("a switch is one step: held still, the page's language, then every word, and only once they are in", async () => {
  await offer("en");
  drawn.length = log.length = 0;
  const said = [];
  const done = S.setLocalePref("zh-CN", { onSpoken: (l) => said.push(`${l} ${t("settings.language.said", { language: formatLocaleLabel(l) })}`) });
  assert.equal(await done, true);
  await settle();
  assert.deepEqual(log.filter((x) => x !== "moves"), ["still", "lang zh-Hans", "drawn 语言 zh-CN"]);
  assert.deepEqual([said, sent, S.localePref(), kept.get(S.SYNCED_KEY)], [["zh-CN 语言：简体中文"], ["zh-CN"], "zh-CN", "zh-CN"]);
  assert.equal(ago(Date.now() - 180_000), "3 分钟前", "times follow it");
  // Back to English, and to System: null, never `auto`, which no row keeps.
  assert.equal(await S.setLocalePref("en"), true);
  assert.equal(await S.setLocalePref("auto"), true);
  await settle();
  assert.deepEqual([sent, S.localePref(), kept.has(S.SYNCED_KEY)], [["zh-CN", "en", null], "auto", false]);
});

test("the row it was chosen on keeps its place on screen and the keyboard", async () => {
  await offer("en");
  const control = { focused: 0, focus() { this.focused++; document.activeElement = this; } };
  const page = { scrolls: true, scrollHeight: 900, clientHeight: 300, scrollTop: 40, parentElement: null };
  const li = { isConnected: true, parentElement: { scrollHeight: 10, clientHeight: 10, parentElement: page }, contains: (el) => el === control, getBoundingClientRect: () => ({ top: S.activeLocale() === "en" ? 100 : 112 }) };
  document.activeElement = control;
  const stop = createRoot((d) => (createEffect(S.activeLocale, () => void (document.activeElement = null)), d));
  await settle();
  document.activeElement = control;
  await S.setLocalePref("zh-TW", { anchor: li });
  stop();
  assert.deepEqual([page.scrollTop, control.focused], [52, 1]);
  document.activeElement = null;
});

test("a hub that refuses it: the page, the choice and what is kept go back", async () => {
  await offer("zh-TW");
  answer = async () => { throw new Error("refused"); };
  assert.equal(await S.setLocalePref("en"), false);
  await settle();
  assert.deepEqual([S.localePref(), S.activeLocale(), attrs.get("lang"), kept.get(S.SYNCED_KEY)], ["zh-TW", "zh-TW", "zh-Hant", "zh-TW"]);
});

test("two choices made one over the other: the last is what holds, however the first is answered", async () => {
  await offer("en");
  let refuse;
  answer = (pref) => (pref === "zh-CN" ? new Promise((_, no) => (refuse = no)) : Promise.resolve());
  const first = S.setLocalePref("zh-CN");
  await settle();
  const second = S.setLocalePref("zh-TW");
  await settle();
  refuse(new Error("late"));
  assert.deepEqual([await first, await second], [true, true], "the first has nothing to say");
  setRow("zh-TW");
  await settle();
  assert.deepEqual([S.localePref(), S.activeLocale()], ["zh-TW", "zh-TW"]);
});

test("a change on another device is followed; a hub that stops offering it is English again", async () => {
  await offer("zh-CN");
  setRow("zh-TW");
  await settle();
  assert.deepEqual([S.activeLocale(), kept.get(S.SYNCED_KEY)], ["zh-TW", "zh-TW"]);
  setOffered(null);
  await settle();
  assert.equal(S.activeLocale(), "zh-TW", "not said yet: as it was");
  setOffered(false);
  await settle();
  assert.deepEqual([S.activeLocale(), attrs.get("lang"), kept.has(S.ENABLED_KEY)], ["en", "en", false]);
});

test("a sign-out takes the language and its mark with it", async () => {
  await offer("zh-CN");
  assert.equal(kept.size, 2);
  S.forgetLocale();
  assert.equal(kept.size, 0, "at once: the page is loaded again right after");
  await settle();
  assert.deepEqual([S.localePref(), kept.size], ["auto", 0], "and nothing writes it back");
  assert.deepEqual([S.activeLocale(), attrs.get("lang")], ["en", "en"], "nor is the page left in it");
  assert.equal(await S.setLocalePref("zh-CN"), false, "none is offered until a hub says so again");
});

test("before a pairing the hub's `/pill.json` says it: the device's language at once, nothing kept, and the welcome has the last word", async () => {
  leave();
  S.forgetLocale();
  await settle();
  const stands = () => [S.activeLocale(), attrs.get("lang"), S.localePref(), kept.size];
  nav.languages = ["zh-TW", "en"];
  S.offerUnpaired(false);
  await settle();
  assert.deepEqual(stands(), ["en", "en", "auto", 0], "a hub that says nothing of it");
  S.offerUnpaired(true);
  await S.localeSettled();
  await settle();
  assert.deepEqual(stands(), ["zh-TW", "zh-Hant", "auto", 0]);
  assert.equal(await S.setLocalePref("zh-CN"), false, "no choice is made before a hub is joined");
  // Another language chosen on the device meanwhile, and the hub of a newer link, which offers none.
  nav.languages = ["zh-CN"];
  for (const f of heard.languagechange ?? []) f();
  await settle();
  if (heard.languagechange) assert.equal(S.activeLocale(), "zh-CN");
  S.offerUnpaired(false);
  await settle();
  assert.deepEqual(stands(), ["en", "en", "auto", 0]);
  // Paired: the page stays as it is until the welcome, and then goes by that alone.
  for (const [says, after] of [[true, ["zh-CN", "zh-Hans", "auto", 1]], [false, ["en", "en", "auto", 0]]]) {
    S.offerUnpaired(true);
    setOffered(null);
    await settle();
    leave = S.connectLocale({ offered, pref: row, save: async () => {} });
    await settle();
    assert.deepEqual(stands(), ["zh-CN", "zh-Hans", "auto", 0], "no English between, and still nothing kept");
    setOffered(says);
    await settle();
    assert.deepEqual(stands(), after, `the welcome says ${says}`);
    // In an app that has a hub, another one's word changes nothing: it may be pairing with that one.
    S.offerUnpaired(!says);
    await settle();
    assert.deepEqual(stands(), after);
    leave();
    S.forgetLocale();
    await settle();
  }
});

test("before a pairing, a choice left by another hub counts for nothing: it is the device's own language", async () => {
  leave();
  S.forgetLocale();
  kept.set(S.SYNCED_KEY, "zh-TW");
  const at = new URL(import.meta.resolve("../src/i18n/store.ts"));
  const F = await import(`${at.href}?start=unpaired`);
  nav.languages = ["en-GB"];
  F.offerUnpaired(true);
  await settle();
  assert.equal(F.activeLocale(), "en");
  F.offerUnpaired(false);
  nav.languages = ["zh-CN"];
  F.offerUnpaired(true);
  await F.localeSettled();
  await settle();
  assert.deepEqual([F.activeLocale(), kept.get(S.SYNCED_KEY), kept.has(S.ENABLED_KEY)], ["zh-CN", "zh-TW", false]);
});

test("a start waits for the words of the language last spoken, and says English where they do not come", async () => {
  const fresh = async (chunks) => {
    Object.assign(__chunks, { fail: new Set(chunks), gate: null });
    const at = new URL(import.meta.resolve("../src/i18n/store.ts"));
    return import(`${at.href}?start=${chunks.length}`);
  };
  kept.set(S.ENABLED_KEY, "1");
  kept.set(S.SYNCED_KEY, "zh-CN");
  attrs.set("lang", "zh-Hans");
  const again = await fresh([]);
  assert.equal(again.activeLocale(), "en", "nothing is in yet");
  again.startLocale();
  await again.localeSettled();
  flush();
  assert.deepEqual([again.activeLocale(), attrs.get("lang")], ["zh-CN", "zh-Hans"]);
  kept.clear();
  const plain = await import(`${new URL(import.meta.resolve("../src/i18n/store.ts")).href}?start=plain`);
  attrs.set("lang", "en");
  log.length = 0;
  plain.startLocale();
  await plain.localeSettled();
  assert.deepEqual([plain.activeLocale(), log], ["en", []], "with nothing kept nothing is touched");
});

test("t fills what it is given, a number as the language writes it; a language by its own name", () => {
  assert.equal(tIn("en", "settings.language.said", { language: "x" }), "Language: x");
  assert.equal(tIn("zh-TW", "settings.language.said", { language: "繁體中文" }), "語言：繁體中文");
  assert.equal(tIn("zh-CN", "settings.language.said", { language: 1204 }), "语言：1,204");
  assert.deepEqual(["en", "zh-CN", "zh-TW"].map(formatLocaleLabel), ["English", "简体中文", "繁體中文"]);
  const said = [];
  const was = console.error;
  console.error = (m) => said.push(m);
  try {
    assert.equal(t("nowhere.at.all"), "nowhere.at.all");
  } finally {
    console.error = was;
  }
  assert.match(said[0], /i18n\/catalogs\/en\/nowhere/);
});

test("a failure of a catalog's chunk is told from any other's", () => {
  assert.equal(C.catalogFailed(new TypeError("Failed to fetch dynamically imported module: https://app.pill.link/assets/i18n-zh-CN-Ab_d12-4.js")), true);
  assert.equal(C.catalogFailed(new TypeError("Failed to fetch dynamically imported module: https://app.pill.link/assets/thread-AbCd1234.js")), false);
  assert.equal(C.catalogFailed(new TypeError("Importing a module script failed.")), false, "no name, and none on its way");
});

test("where the browser names no file, as WebKit: the integrations' names that do not come never load the page again", async () => {
  const I = await load("settings/integrations/integrationSaid.ts");
  const { chunkReload } = await load("shell/freshReload.ts");
  const { isChunkLoadError } = await load("shell/chunkLoadError.ts");
  const unnamed = () => new TypeError("Importing a module script failed.");
  const tab = new Map();
  let reloads = 0;
  const chunkFailed = chunkReload({
    notLoaded: isChunkLoadError,
    catalog: C.catalogFailed,
    bundled: () => false,
    held: () => false,
    offer: () => assert.fail("nothing is offered"),
    store: () => ({ getItem: (k) => tab.get(k) ?? null, setItem: (k, v) => void tab.set(k, String(v)), removeItem: (k) => void tab.delete(k) }),
    address: () => "https://hub.test/healthz",
    probe: async () => "ok",
    reload: () => void reloads++,
  });
  // As Vite imports one: the page hears of a failure (`vite:preloadError`) before whoever asked for the file does.
  const heardOf = [];
  const was = [globalThis.__said, console.warn];
  globalThis.__said = () => Promise.reject(unnamed()).catch((e) => { heardOf.push(chunkFailed(e)); throw e; });
  console.warn = () => {};
  try {
    for (const l of ["zh-CN", "zh-TW", "zh-CN"]) await I.loadIntegrationsSaid(l);
  } finally {
    [globalThis.__said, console.warn] = was;
  }
  await Promise.all(heardOf);
  assert.deepEqual([heardOf.length, reloads, tab.size], [3, 0, 0], "each is asked for anew, and the page stays");
  // None is on its way any more: the same words are another chunk's, which the page loads again for.
  assert.equal(C.catalogFailed(unnamed()), false);
  await chunkFailed(unnamed());
  assert.equal(reloads, 1);
});
