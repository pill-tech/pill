// The language before the app runs (`public/boot-guard.js`): a reload in Chinese says so on the page and in the boot
// loader's own words before a frame is painted, and one on a hub that does not offer it, or never heard from, is
// index.html as it is. The guard works the language out by itself, held here to `i18n/detect.ts` and the `boot` catalogs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import vm from "node:vm";
import { APP, SRC, load } from "./appearance-lib.mjs";

const GUARD = readFileSync(join(APP, "public/boot-guard.js"), "utf8");
const INDEX = readFileSync(join(APP, "index.html"), "utf8");
const MAIN = readFileSync(join(SRC, "main.tsx"), "utf8");
const D = await load("i18n/detect.ts");
const { boot: EN } = await load("i18n/catalogs/en/boot.ts");
const BOOT = { en: EN, "zh-CN": (await load("i18n/catalogs/zh-CN/boot.ts")).boot, "zh-TW": (await load("i18n/catalogs/zh-TW/boot.ts")).boot };

/** The guard run in a page's head, its body then read (`p.parse()`); `kept` is its storage. */
function page(kept = {}, languages = ["en-US"], { storage = true, lastReload = 0, observer = true } = {}) {
  const attrs = { lang: "en" };
  const element = (tag) => ({ tagName: tag, textContent: "", children: [], attrs: {}, setAttribute(k, v) { this.attrs[k] = v; }, append(...c) { this.children.push(...c); }, replaceChildren(...c) { this.children = c; }, addEventListener() {} });
  const root = element("div");
  const words = Object.assign(element("b"), { textContent: "Connecting…" });
  const p = { attrs, words, root, watching: 0, writes: 0 };
  let parsed = false;
  const seers = new Set();
  const window = { addEventListener: (type, fn) => type === "error" && (p.fail = fn), removeEventListener() {}, matchMedia: () => ({ matches: false }) };
  const ctx = {
    window,
    document: {
      documentElement: { setAttribute: (k, v) => ((attrs[k] = v), k === "lang" && p.writes++), style: { setProperty() {} } },
      head: { append() {} },
      createElement: element,
      querySelector: (q) => (q === "#root>.boot>b" && parsed ? words : null),
      getElementById: (id) => (id === "root" && parsed ? root : null),
      addEventListener: (type, fn) => type === "DOMContentLoaded" && (p.ready = fn),
    },
    navigator: { languages, language: languages[0], userAgent: "" },
    location: { search: "", href: "https://app.pill.link/", protocol: "https:", host: "app.pill.link", reload() {} },
    localStorage: { getItem: (k) => { if (!storage) throw new Error("denied"); return kept[k] ?? null; } },
    sessionStorage: { getItem: () => String(lastReload), setItem() {} },
    URLSearchParams, URL, console: { error() {} },
  };
  if (observer) ctx.MutationObserver = class { constructor(f) { this.f = f; } observe() { p.watching++; seers.add(this); } disconnect() { p.watching--; seers.delete(this); } };
  vm.runInNewContext(GUARD, ctx);
  p.parse = () => { parsed = true; for (const s of [...seers]) s.f(); return p; };
  /** More of the loader's words read, seen by whoever watches (`seen: false`: not before the page is whole). */
  p.more = (text, seen = true) => { words.textContent += text; if (seen) for (const s of [...seers]) s.f(); return p; };
  p.guard = window.__pillBootGuard;
  return p;
}
const ON = { "pill.locale.enabled": "1" };

test("on a hub not known to offer the languages the page is index.html's, whatever the device speaks or was chosen", () => {
  for (const kept of [{}, { "pill.locale.synced": "zh-CN" }]) {
    const p = page(kept, ["zh-CN"]).parse();
    assert.deepEqual([p.attrs, p.words.textContent, p.watching, p.writes], [{ lang: "en", "data-mode": "ink" }, "Connecting…", 0, 0]);
    assert.equal(p.guard.words.lang, "en");
  }
  assert.equal(page(ON, ["zh-CN"], { storage: false }).parse().words.textContent, "Connecting…", "no storage: English");
});

test("the language chosen, else the device's, is on the page and in the loader's words before they are painted", () => {
  for (const [kept, languages, lang, words] of [
    [{ "pill.locale.synced": "zh-CN" }, ["en-US"], "zh-Hans", "正在连接…"],
    [{ "pill.locale.synced": "zh-TW" }, ["zh-CN"], "zh-Hant", "正在連線…"],
    [{ "pill.locale.synced": "en" }, ["zh-CN"], "en", "Connecting…"],
    [{}, ["zh-HK", "en"], "zh-Hant", "正在連線…"],
    [{}, ["fr", "zh"], "zh-Hans", "正在连接…"],
    [{ "pill.locale.synced": "auto" }, ["zh-TW"], "zh-Hant", "正在連線…"],
    [{ "pill.locale.synced": "constructor" }, ["en"], "en", "Connecting…"],
  ]) {
    const p = page({ ...ON, ...kept }, languages);
    assert.equal(p.attrs.lang, lang, "in the head, before there is a body");
    p.parse();
    assert.equal(p.words.textContent, words, JSON.stringify([kept, languages]));
    assert.ok(p.watching <= 1, "the words alone are watched, until the page is read");
    p.ready?.();
    assert.deepEqual([p.watching, p.words.textContent], [0, words]);
  }
});

test("a page that comes in two parts, cut inside the loader's words, never says both languages", () => {
  for (const seen of [true, false]) {
    const p = page({ ...ON, "pill.locale.synced": "zh-CN" });
    p.words.textContent = "Conn";
    p.parse();
    assert.equal(p.words.textContent, "正在连接…");
    p.more("ecting…", seen);
    if (seen) assert.equal(p.words.textContent, "正在连接…", "before it is painted");
    p.ready();
    assert.deepEqual([p.words.textContent, p.watching], ["正在连接…", 0]);
  }
});

test("a page whose loader never comes stops watching as it is read", () => {
  const p = page({ ...ON, "pill.locale.synced": "zh-CN" });
  assert.equal(p.watching, 1);
  p.ready();
  assert.equal(p.watching, 0);
});

test("a start that fails says so in the same language", () => {
  for (const [locale, words] of Object.entries(BOOT)) {
    const p = page({ ...ON, "pill.locale.synced": locale }, ["en"], { lastReload: Date.now() }).parse();
    p.fail({ target: null, message: "x", filename: "https://app.pill.link/assets/a.js", error: new Error("x") });
    assert.deepEqual(p.root.children[0].children.map((c) => c.textContent), [words.failed, words.reload], locale);
  }
});

test("the guard's words are the catalogs', and it picks a language as the app does", () => {
  for (const [locale, words] of Object.entries(BOOT)) {
    const { lang, ...said } = page({ ...ON, "pill.locale.synced": locale }).guard.words;
    assert.deepEqual({ ...said }, { ...words }, locale);
    assert.equal(lang, D.htmlLangFor(locale));
  }
  assert.ok(INDEX.includes(`<b>${EN.connecting}</b>`) && INDEX.includes('<html lang="en">'));
  const tags = ["en", "en-GB", "EN_us", "zh", "zh-CN", "zh-SG", "zh-TW", "zh-HK", "zh-MO", "zh_TW", "zh-Hant", "zh-Hans", "zh-Hant-CN", "zh-Hans-HK", "ZH-hant-mo", "fr", "ja-JP", "", "zhx", "e"];
  const lists = [[], ...tags.map((t) => [t]), ...tags.flatMap((a) => tags.map((b) => [a, b]))];
  for (const languages of lists) for (const pref of [null, "auto", "en", "zh-CN", "zh-TW", "zh", "ja"]) {
    const got = page({ ...ON, ...(pref === null ? {} : { "pill.locale.synced": pref }) }, languages).attrs.lang;
    assert.equal(got, D.htmlLangFor(D.resolveLocale(pref, languages)), JSON.stringify([pref, languages]));
  }
});

test("the app waits for the words before it draws, and says the loader's own through the same catalog", () => {
  assert.match(MAIN, /startAppearance\(\);\n[^\n]*\nstartLocale\(\);/);
  for (const drawn of [/lateSheets\(\), localeSettled\(\)\]\);\n\s*const phone = narrowWindow\(\);\n\s*render\(\(\) => <SecretForm/, /lateSheets\(\), localeSettled\(\)\]\);\n\s*render\(\(\) => <Choosing/, /signInPage\(\), localeSettled\(\)\]\)/, /joinLocale\(\);\n\s*flush\(\);\n\s*await Promise\.all\(\[first, localeSettled\(\)\]\);/]) assert.match(MAIN, drawn);
  assert.doesNotMatch(MAIN.replace(/^\s*(?:\/\/|\*).*$/gm, ""), /"Connecting…"|"Reload"|"Pill couldn't start"/);
});
