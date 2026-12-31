// Open Source Licenses in the app (Settings, General, About): opened from its row on a phone, every text in
// public/licenses opened from its own row and drawn whole, nothing asked of any other address, and a text that does not
// load says so and loads when asked again.
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { licenseIndex } from "../tools/license-index.mjs";
import { load } from "./ts.mjs";

const LICENSES = resolve(dirname(fileURLToPath(import.meta.url)), "../public/licenses");
globalThis.__PILL_LICENSES__ = licenseIndex(LICENSES);
const { LICENSE_TEXTS, licenseSections } = await load("settings/licenses/catalog");
const { fencedParts, isMarkdown } = await load("settings/licenses/textShape");
// A Markdown file's words and the texts it quotes, a quoted Markdown file's own in their place (Licenses.tsx `Notices`).
const partsOf = (md) => fencedParts(md).flatMap((p) => (p.fenced && isMarkdown(p.text) ? partsOf(p.text) : [p]));
const J = JSON.stringify;
const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const row = (key) => `document.querySelector('.us-page button.us-row[data-detail-key=${J(key)}]')`;

test("on a phone: from About to every licence text, whole, from the app's own files", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && __pill.the().status?.line === 'open'`, 30_000);
    await app.run(`(location.hash = '#/settings/general', true)`);
    await app.until(`!!${row("general:licenses")}`, 20_000);
    assert.equal(await app.run(`${row("general:licenses")}.closest('section').dataset.secName`), "About");
    await app.run(`(${row("general:licenses")}.scrollIntoView({ block: 'center' }), performance.clearResourceTimings(), ${row("general:licenses")}.click(), true)`);
    await app.until(`${title} === 'Open Source Licenses'`, 10_000);
    // General was left at its foot: the list starts at its top all the same.
    const seen = (sel) => `(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return r.top >= document.querySelector('.us-page .u-bar').getBoundingClientRect().bottom - 1 && r.top < innerHeight / 2; })()`;
    await app.until(seen(".lic-list .u-search"), 3_000);
    const keys = await app.run(`[...document.querySelectorAll('.lic-list button.us-row')].map((b) => b.dataset.detailKey)`);
    assert.deepEqual(keys, licenseSections("").flatMap((s) => s.texts).map((x) => `license:${x.id}`));
    const opened = [];
    for (const x of LICENSE_TEXTS) {
      await app.run(`(${row(`license:${x.id}`)}.click(), true)`);
      await app.until(`${title} === ${J(x.name)} && !!document.querySelector('.lic-doc[data-license=${J(x.id)}]')`, 10_000);
      assert.equal(await app.run(seen(".lic-doc")), true, `${x.file} opens at its top`);
      const file = readFileSync(resolve(LICENSES, x.file), "utf8");
      const drawn = await app.run(`[...document.querySelectorAll('.lic-doc .lic-text')].map((e) => e.textContent)`);
      if (x.file.endsWith(".md")) {
        assert.deepEqual(drawn, partsOf(file).filter((p) => p.fenced).map((p) => p.text), x.file);
        await app.until(`!!document.querySelector('.lic-md [data-markdown=h2]')`, 10_000);
        const heads = await app.run(`document.querySelectorAll('.lic-md [data-markdown=h2]').length`);
        // On a phone a table's row is a record: each cell beside its column's name, nothing scrolled to and nothing cut.
        // What is quoted, fenced or line by line, stands on one flat panel: no line, the page's own ink.
        const quoted = await app.run(`['.lic-quote', '.lic-md [data-markdown=blockquote]'].map((s) => { const c = getComputedStyle(document.querySelector('.lic-doc ' + s)); return [c.borderWidth, c.backgroundColor, c.borderRadius, c.padding, c.color === getComputedStyle(document.querySelector('.lic-doc')).color].join(); })`);
        assert.equal(quoted[0], quoted[1]);
        assert.match(quoted[0], /^0px,.*,true$/);
        const tables = await app.run(`[...document.querySelectorAll('.lic-md .pz-tw')].map((b) => { b.scrollIntoView({ block: 'center' }); const page = document.querySelector('.lic-doc').getBoundingClientRect(); return { wide: b.scrollWidth - b.clientWidth, tab: b.hasAttribute('tabindex'), cut: [...b.querySelectorAll('td')].filter((c) => c.getBoundingClientRect().right > page.right + 0.5 || c.scrollWidth > c.clientWidth).length, unnamed: [...b.querySelectorAll('td')].filter((c) => !c.dataset.label).length }; })`);
        assert.ok(tables.length >= 5, `${tables.length} tables`);
        for (const x of tables) assert.deepEqual(x, { wide: 0, tab: false, cut: 0, unnamed: 0 });
        assert.equal(heads, partsOf(file).filter((p) => !p.fenced).flatMap((p) => p.text.match(/^## /gm) ?? []).length, x.file);
      } else assert.deepEqual(drawn, [file], x.file);
      assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth && document.querySelector('.lic-doc').scrollWidth <= document.querySelector('.lic-doc').clientWidth`), true, `${x.file} scrolls sideways`);
      opened.push(x.file);
      await app.run(`(document.querySelector('.us-page .u-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a').click(), true)`);
      await app.until(`${title} === 'Open Source Licenses' && document.activeElement === ${row(`license:${x.id}`)}`, 10_000);
      const at = await app.run(`(({ top, bottom }) => top >= 0 && bottom <= innerHeight)(${row(`license:${x.id}`)}.getBoundingClientRect())`);
      assert.equal(at, true, `Back shows the row of ${x.file}`);
    }
    assert.deepEqual(opened.sort(), readdirSync(LICENSES).filter((f) => f !== "NOTICE").sort());
    const asked = await app.run(`performance.getEntriesByType('resource').map((e) => e.name)`);
    const here = await app.run(`location.origin`);
    assert.deepEqual(asked.filter((u) => !u.startsWith(here) && !/^(data|blob):/.test(u)), []);
    assert.equal(asked.filter((u) => u.includes("/licenses/")).length, LICENSE_TEXTS.length, "each asked for once");

    // The filter.
    const type = (v) => app.run(`(() => { const i = document.querySelector('.lic-list .u-search-in'); i.value = ${J(v)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await type("carlito");
    await app.until(`document.querySelectorAll('.lic-list button.us-row').length === 2`, 5_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.lic-list section')].map((s) => s.dataset.secName)`), ["Office fonts", "PDF fonts"]);
    // What was found is still there on the way back from it.
    await app.run(`(${row("license:license-carlito")}.click(), true)`);
    await app.until(`!!document.querySelector('.lic-doc[data-license=license-carlito]')`, 10_000);
    await app.run(`(document.querySelector('.us-page .u-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a').click(), true)`);
    await app.until(`document.querySelector('.lic-list .u-search-in')?.value === 'carlito' && document.activeElement === ${row("license:license-carlito")}`, 5_000);
    assert.equal(await app.run(`document.querySelectorAll('.lic-list button.us-row').length`), 2);
    await type("zzz");
    await app.until(`document.querySelector('.lic-list .us-none')?.textContent === 'Nothing found'`, 5_000);
  } finally {
    await app.close();
  }
});

test("a text that does not load says so, and loads when asked again", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && __pill.the().status?.line === 'open'`, 30_000);
    // As Capacitor answers a file it does not have: the app's page, a 200.
    await app.run(`(() => { const f = window.fetch.bind(window); window.__away = true; window.fetch = (u, o) => (window.__away && String(u).includes('/licenses/') ? Promise.resolve(new Response('<!doctype html><html></html>')) : f(u, o)); return true; })()`);
    await app.run(`(location.hash = '#/settings/general/licenses/ofl-inter', true)`);
    await app.until(`document.querySelector('.us-page .u-fail')?.textContent.includes('This text did not load.')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.us-page .us-sec-a').disabled`), true, "nothing to copy");
    await app.run(`(window.__away = false, document.querySelector('.us-page .u-fail button').click(), true)`);
    await app.until(`document.querySelector('.lic-doc .lic-text')?.textContent.startsWith('Copyright 2020 The Inter Project Authors')`, 10_000);
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.lic-text > p:not(:first-child):not([data-head])')).marginTop`), "16px", "a gap between paragraphs");
    assert.equal(await app.run(`document.querySelector('.us-page .us-sec-a').disabled`), false);
    // From a page that is not at the root, as after a pairing link, a text is still the app's own.
    await app.run(`(history.replaceState(null, '', '/pair/hub#/settings/general/licenses/ofl-newsreader'), dispatchEvent(new HashChangeEvent('hashchange')), true)`);
    await app.until(`document.querySelector('.lic-doc[data-license=ofl-newsreader] .lic-text')?.textContent.startsWith('Copyright')`, 10_000);
    await app.run(`(history.replaceState(null, '', '/#/settings/general/licenses/ofl-newsreader'), true)`);
    // An address that names no text.
    await app.run(`(location.hash = '#/settings/general/licenses/none', true)`);
    await app.until(`${title} === 'Not found'`, 10_000);
  } finally {
    await app.close();
  }
});

/** The Android app as the page meets it: `notices` is what it answers `buildNotices`, null in one from before it. */
const ANDROID = (notices) => `(() => {
  const own = {
    addListener: () => Promise.resolve({ remove() {} }),
    ...(${J(notices)} ? { buildNotices: async () => ((window.__asked = (window.__asked ?? 0) + 1), await new Promise((r) => setTimeout(r, 300)), (window.__answered = true), { notices: ${J(notices)} }) } : {}),
    clipboardWrite: async ({ text }) => ((window.__copied = text), { ok: true }),
    clipboardRead: async () => ({ status: "empty" }),
  };
  const plugin = new Proxy(own, { get: (t, k) => t[k] ?? (k === "then" ? undefined : async () => { throw Object.assign(new Error("not implemented"), { code: "UNIMPLEMENTED" }); }) });
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "android", registerPlugin: () => plugin };
})();`;

test("in an Android app with licence texts of its own: listed with the notices, found, opened, copied; in one from before, not there and nothing said", async (t) => {
  const rule = "=".repeat(80);
  // As the app writes it (`GoogleNotices` in pill/mobile/android/app/build.gradle.kts).
  const text = `Upstream notices.\n\n${rule}\nDagger\nError Prone\n${rule}\n\n${readFileSync(resolve(LICENSES, "LICENSE-Apache-2.0.txt"), "utf8").trim()}\n\n${rule}\nJSR 305\n${rule}\n\nCopyright (c) 2007-2009, JSR305 expert group\nAll rights reserved.\n`;
  const notice = { file: "THIRD_PARTY_NOTICES-app-libraries.txt", name: "App libraries", text };
  const id = "third_party_notices-app-libraries";
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  const names = `[...document.querySelectorAll('.lic-list section[data-sec-name="Notices"] button.us-row')].map((b) => b.dataset.detailKey)`;
  const shared = licenseSections("")[0].texts.map((x) => `license:${x.id}`);
  let script = null;
  const open = async (notices, hash) => {
    if (script) await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: script });
    ({ identifier: script } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `window.__said = []; addEventListener("error", (e) => __said.push(e.message)); addEventListener("unhandledrejection", (e) => __said.push(String(e.reason)));\n${ANDROID(notices)}` }));
    await app.run(`(location.hash = ${J(hash)}, true)`);
    await app.send("Page.reload");
    await app.until(`!!window.Capacitor && !!document.querySelector('.us-page #us-t')`, 30_000);
  };
  try {
    await app.until(`typeof __pill !== 'undefined' && __pill.the().status?.line === 'open'`, 30_000);
    // Opened at its own address, before the app has said it has it: waited for, never "Not found".
    await open([notice], `#/settings/general/licenses/${id}`);
    assert.notEqual(await app.run(title), "Not found");
    await app.until(`${title} === "App libraries" && !!document.querySelector('.lic-doc[data-license=${J(id)}]')`, 10_000);
    assert.equal(await app.run(`document.querySelector('.lic-doc .lic-text').textContent`), text);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.lic-doc .lic-text b')].map((b) => b.textContent.trim()).filter((s) => ["Dagger", "Error Prone", "JSR 305"].includes(s))`), ["Dagger", "Error Prone", "JSR 305"]);
    assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth && document.querySelector('.lic-doc').scrollWidth <= document.querySelector('.lic-doc').clientWidth`), true, "scrolls sideways");
    await app.run(`(document.querySelector('.us-page .us-sec-a').click(), true)`);
    await app.until(`window.__copied === ${J(text)}`, 5_000);
    await app.run(`(document.querySelector('.us-page .u-bar nav.u-cr .u-cr-it[data-parent]>.u-cr-a').click(), true)`);
    await app.until(`${title} === 'Open Source Licenses' && document.querySelectorAll('.lic-list button.us-row').length > 3`, 10_000);
    assert.deepEqual(await app.run(names), [...shared, `license:${id}`]);
    await app.run(`(() => { const i = document.querySelector('.lic-list .u-search-in'); i.value = 'app libraries'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    await app.until(`document.querySelectorAll('.lic-list button.us-row').length === 1`, 5_000);
    assert.deepEqual(await app.run(names), [`license:${id}`]);
    assert.deepEqual(await app.run(`performance.getEntriesByType('resource').map((e) => e.name).filter((u) => u.includes(${J(notice.file)}))`), [], "never asked for as a file");
    // Asked as General opens, so the list is drawn with it: once, though the pages open after it.
    await open([notice], "#/settings/general");
    await app.until(`window.__answered === true && !!document.querySelector('button.us-row[data-detail-key="general:licenses"]')`, 30_000);
    const first = await app.run(`new Promise((done) => {
      const look = () => document.querySelector('.lic-list button.us-row') && (seen.disconnect(), done(${names}));
      const seen = new MutationObserver(look);
      seen.observe(document.body, { childList: true, subtree: true });
      document.querySelector('button.us-row[data-detail-key="general:licenses"]').click();
    })`);
    assert.deepEqual(first, [...shared, `license:${id}`], "in the list as it is first drawn");
    assert.equal(await app.run(`window.__asked`), 1);
    // An app from before it.
    await open(null, "#/settings/general/licenses");
    await app.until(`document.querySelectorAll('.lic-list button.us-row').length === ${LICENSE_TEXTS.length}`, 10_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.deepEqual(await app.run(names), shared);
    assert.deepEqual(await app.run(`window.__said`), []);
    await app.run(`(location.hash = '#/settings/general/licenses/${id}', true)`);
    await app.until(`${title} === 'Not found'`, 10_000);
  } finally {
    await app.close();
  }
});
