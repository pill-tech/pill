// The app's language in the real app, in a headless Chrome over the demo's hub (CHROME and target/release/pill-hub): the
// Language row stands under Your name where the hub offers it and nowhere else; a choice changes the whole page in place,
// the row where it stood; it is the hub's, and the next start speaks it from its first frame; Chinese is set in its own
// type and English is left as it was; and the Enter that picks a word is the input method's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp, rows } from "./browser.mjs";

const J = JSON.stringify;
const NAMES = `[...document.querySelectorAll('.us-page .us-sec[data-sec-name=Workspace] .us-row-n')].map((e) => e.textContent.trim())`;
const ROW = `document.querySelector('.us-page li[data-find=Language]')`;
const SELECT = `${ROW}.querySelector('select')`;
const general = (app) => app.run(`(location.hash = '#/settings/general', true)`).then(() => app.until(`${NAMES}.length > 3`, 30_000));
const choose = (app, value) => app.run(`(() => { const s = ${SELECT}; s.focus(); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
const lang = `document.documentElement.lang`;
// Each language's words once (`zh-CN`), and its integrations' names (`zh-CN-integrations`): a file may have one of a line in
// front of it, by the same name (`chunkFileNames`, chunks.ts).
const chunks = `[...new Set(performance.getEntriesByType('resource').map((e) => /\\/assets\\/i18n-(zh-(?:CN|TW)(?:-integrations)?)-/.exec(e.name)?.[1]).filter(Boolean))].sort()`;
const kept = (app) => rows(app.hub, "member")[0].ui_prefs?.locale ?? null;
async function hubHas(app, want) {
  for (let i = 0; i < 80; i++) {
    if (kept(app) === want) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.equal(kept(app), want);
}

test("a hub that does not offer it: no row, no find, no Chinese asked for, on a device in Chinese", { timeout: 180_000 }, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "-i18n_chinese" });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.send("Emulation.setLocaleOverride", { locale: "zh-CN" });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "Object.defineProperty(navigator, 'languages', { get: () => ['zh-CN'] })" });
    await app.run("(window.__old = true, location.reload(), true)").catch(() => {});
    await app.until("!window.__old && typeof __pill !== 'undefined' && __pill.whole !== false", 30_000);
    await general(app);
    assert.deepEqual((await app.run(NAMES)).slice(0, 2), ["Your name", "Assistant name"]);
    assert.deepEqual(await app.run(`[${lang}, ${ROW}, ${chunks}, localStorage.getItem('pill.locale.enabled')]`), ["en", null, [], null]);
  } finally {
    await app.close();
  }
});

test("a hub that offers it: chosen, drawn in place, kept, and spoken from the next start's first frame", { timeout: 300_000 }, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "i18n_chinese" });
  const app = await openApp({ width: 1440, height: 420, hover: true, signal: t.signal });
  try {
    await app.until("localStorage.getItem('pill.locale.enabled') === '1'", 30_000);
    await general(app);
    await t.test("the second row, each language in its own script, and on System the one it found under the name", async () => {
      assert.deepEqual((await app.run(NAMES)).slice(0, 3), ["Your name", "Language", "Assistant name"]);
      assert.deepEqual(await app.run(`[...${SELECT}.options].map((o) => [o.value, o.text.trim(), o.lang])`), [["auto", "System", ""], ["en", "English", "en"], ["zh-CN", "简体中文", "zh-Hans"], ["zh-TW", "繁體中文", "zh-Hant"]]);
      assert.deepEqual(await app.run(`[${SELECT}.value, ${ROW}.querySelector('.us-row-s').textContent.trim(), ${ROW}.querySelector('.us-help')]`), ["auto", "English", null]);
    });
    await t.test("nothing Chinese is fetched until the pointer comes to it", async () => {
      assert.deepEqual(await app.run(chunks), []);
      const [x, y] = await app.run(`(() => { const b = ${ROW}.getBoundingClientRect(); return [b.x + 40, b.y + b.height / 2]; })()`);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await app.until(`${chunks}.length === 2`, 10_000);
      assert.deepEqual(await app.run(`[${chunks}, ${lang}]`), [["zh-CN", "zh-TW"], "en"]);
    });
    await t.test("the page changes in one step, the row where it stood and in focus, and says so once", async () => {
      await app.run(`(() => {
        const page = document.querySelector('.us-main');
        page.scrollTop = 30;
        window.__seen = [];
        window.__at = ${ROW}.getBoundingClientRect().top;
        const look = () => { const now = document.documentElement.lang + ' ' + ${ROW}.querySelector('.us-row-n').textContent.trim(); if (window.__seen.at(-1) !== now) window.__seen.push(now); window.__raf = requestAnimationFrame(look); };
        look();
        return true;
      })()`);
      await choose(app, "zh-CN");
      await app.until(`${lang} === 'zh-Hans'`, 10_000);
      await hubHas(app, "zh-CN");
      await app.until(`${ROW}.querySelector('[aria-busy]') === null`, 10_000);
      assert.deepEqual(await app.run(`(cancelAnimationFrame(window.__raf), window.__seen)`), ["en Language", "zh-Hans 语言"], "never one without the other");
      const now = await app.run(`({ moved: Math.round(Math.abs(${ROW}.getBoundingClientRect().top - window.__at)), focus: document.activeElement === ${SELECT}, value: ${SELECT}.value, system: ${SELECT}.options[0].text.trim(), under: ${ROW}.querySelector('.us-row-s'), said: document.querySelector('[data-announcer=polite] span')?.textContent, toasts: document.querySelectorAll('.u-toasts li').length })`);
      assert.equal(await app.run(`${SELECT}.parentElement.querySelector('.sel-v').lang`), "zh-Hans", "a finger's words over the list are in its script too");
      assert.deepEqual(now, { moved: 0, focus: true, value: "zh-CN", system: "跟随系统", under: null, said: "语言：简体中文", toasts: 0 });
    });
    await t.test("Chinese type: its faces, no tracking, no capitals, a line to read in, labels whole", async () => {
      const got = await app.run(`(() => {
        const cs = (e) => getComputedStyle(e);
        const h = cs(document.querySelector('.us-page .us-sec-h > h2'));
        const probe = (html) => { const d = document.createElement('div'); d.innerHTML = html; document.querySelector('.scr.pd').append(d); return d; };
        const p = probe('<p id=a style="font:var(--t-read)">你好</p><p id=b lang="" style="font:var(--t-read)">Hello</p><p id=c lang="zh-Hans" style="font:var(--t-read)">你 <em>好</em></p><button class="u-btn" id=d style="width:30px">不影响进度</button>');
        const q = (id) => cs(p.querySelector('#' + id));
        const out = { sans: h.fontFamily, h2: [h.fontSize, h.lineHeight, h.letterSpacing, h.textTransform], read: [q('a').lineHeight, q('b').lineHeight, q('c').lineHeight], em: [cs(p.querySelector('em')).fontStyle, cs(p.querySelector('em')).fontWeight], label: [q('d').wordBreak, q('d').overflowWrap] };
        p.remove();
        return out;
      })()`);
      assert.match(got.sans, /^"Instrument Sans", ui-sans-serif, "PingFang SC", "Microsoft YaHei UI", "Microsoft YaHei", sans-serif$/);
      assert.deepEqual(got.h2, ["12px", "16px", "normal", "none"].map((v, i) => (i === 2 ? got.h2[2] : v)));
      assert.ok(["normal", "0px"].includes(got.h2[2]), got.h2[2]);
      assert.deepEqual([got.read, got.em, got.label], [["26px", "24px", "26px"], ["normal", "600"], ["keep-all", "break-word"]]);
    });
    await t.test("no small size goes under 11px at the smallest text", async () => {
      const sizes = await app.run(`(__pillAppearance.changeDevice({ fontScale: 85 }), new Promise((r) => requestAnimationFrame(() => { const e = document.createElement('i'); document.body.append(e); const px = ['11', '11_5', '12', '12_5'].map((n) => (e.style.fontSize = 'var(--u-fs-' + n + ')', getComputedStyle(e).fontSize)); e.remove(); __pillAppearance.changeDevice({ fontScale: 100 }); r(px); })))`);
      for (const px of sizes) assert.ok(parseFloat(px) >= 11, sizes.join());
    });
    await t.test("the search of Settings finds it in any language, and goes to its row", async () => {
      for (const words of ["language", "語言", "简体中文", "yuyan"]) {
        await app.run(`(() => { const i = document.querySelector('.us-side .u-search-in'); i.focus(); i.value = ${J(words)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
        await app.until(`[...document.querySelectorAll('.us-find button')].some((b) => b.textContent.trim() === '语言')`, 5_000);
      }
      const key = (keyCode) => app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: keyCode, nativeVirtualKeyCode: keyCode });
      // The Enter that picks a word, as WebKit sends it: the search stays as it was typed.
      await key(229);
      await new Promise((r) => setTimeout(r, 200));
      assert.equal(await app.run(`document.querySelector('.us-side .u-search-in').value`), "yuyan");
      await key(13);
      await app.until(`${ROW}?.hasAttribute('data-found')`, 5_000);
    });
    await t.test("a reload says no English word before the app, and is in Chinese as the app is first drawn", async () => {
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `(() => { const w = (window.__boot = []); const look = () => { const now = (document.documentElement?.lang ?? '') + '|' + (document.querySelector('.boot > b')?.textContent ?? ''); if (w.at(-1) !== now) w.push(now); requestAnimationFrame(look); }; requestAnimationFrame(look); })()` });
      await app.run("(window.__old = true, location.reload(), true)").catch(() => {});
      await app.until(`!window.__old && typeof __pill !== 'undefined' && !!${ROW}`, 30_000);
      const painted = await app.run("window.__boot");
      assert.ok(painted.every((p) => p === "zh-Hans|" || p === "zh-Hans|正在连接…"), painted.join(" ; "));
      assert.equal(await app.run(`${ROW}.querySelector('.us-row-n').textContent.trim()`), "语言");
    });
    await t.test("chosen on another device it is followed; System is the device's own again, and nothing is kept", async () => {
      const { cmd } = await import("./browser.mjs");
      cmd(app.hub, "member.set_ui_prefs", { locale: "zh-TW" });
      await app.until(`${lang} === 'zh-Hant' && ${ROW}.querySelector('.us-row-n').textContent.trim() === '語言'`, 10_000);
      await choose(app, "auto");
      await app.until(`${lang} === 'en' && ${ROW}.querySelector('.us-row-n').textContent.trim() === 'Language'`, 10_000);
      await hubHas(app, null);
      await app.until("localStorage.getItem('pill.locale.synced') === null", 5_000);
    });
    await t.test("words that do not come leave the page whole in English, and the same language chosen again asks anew", async () => {
      const { cmd } = await import("./browser.mjs");
      await app.send("Network.enable", {});
      await app.send("Network.setCacheDisabled", { cacheDisabled: true });
      await app.send("Network.setBypassServiceWorker", { bypass: true });
      await app.send("Network.setBlockedURLs", { urls: ["*i18n-zh-CN-*"] });
      await app.run("(window.__old = true, location.reload(), true)").catch(() => {});
      await app.until(`!window.__old && typeof __pill !== 'undefined' && !!${ROW}`, 30_000);
      // Words that do not come never load the page again (`catalogFailed`): this one is marked, and is still here at the end.
      await app.run("(window.__same = true)");
      cmd(app.hub, "member.set_ui_prefs", { locale: "zh-CN" });
      // The page is in English and the row says so, with none of the list chosen: English is then a change like any other.
      const missing = `localStorage.getItem('pill.locale.synced') === 'zh-CN' && ${SELECT}.value === '' && ${ROW}.querySelector('.sel-v').textContent.trim() === 'English'`;
      await app.until(missing, 10_000);
      assert.deepEqual(await app.run(`[${lang}, ${ROW}.querySelector('.us-row-n').textContent.trim()]`), ["en", "Language"]);
      // English chosen there lets go of the Chinese that did not come, here and in the hub.
      await choose(app, "en");
      await app.until(`localStorage.getItem('pill.locale.synced') === 'en' && ${SELECT}.value === 'en'`, 10_000);
      await hubHas(app, "en");
      assert.equal(await app.run(lang), "en");
      cmd(app.hub, "member.set_ui_prefs", { locale: "zh-CN" });
      await app.until(missing, 10_000);
      await app.send("Network.setBlockedURLs", { urls: [] });
      await choose(app, "zh-CN");
      await app.until(`${lang} === 'zh-Hans' && ${SELECT}.value === 'zh-CN'`, 10_000);
      assert.equal(kept(app), "zh-CN");
      assert.deepEqual(await app.run("[window.__same === true, sessionStorage.getItem('pill.chunk-reload')]"), [true, null], "the page was not loaded again");
    });
  } finally {
    await app.close();
    delete process.env.PILL_DEMO_HUB_ENV;
  }
});
