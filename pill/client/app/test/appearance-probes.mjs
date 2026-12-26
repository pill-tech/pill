// What the Appearance choices do to the real app, as checks any engine can run: Chrome's suite
// (appearance-browser.test.mjs) and Playwright's WebKit and Chromium (appearance-engines.mjs) drive the same ones over the
// demo's hub. The choices are made through the test hook main.tsx leaves (`__pillAppearance`), as no screen makes them yet.
//
// `app`: { run(expr), until(expr, ms), reduce(on), reload(), touch: a finger's screen }.

import assert from "node:assert/strict";

const J = JSON.stringify;
const A = "__pillAppearance";
/** Two frames: a choice drawn, its styles settled and the held frame let go of. */
const FRAMES = "new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 60))))";
const device = (app, patch) => app.run(`(${A}.changeDevice(${J(patch)}), ${FRAMES})`);
const synced = (app, patch) => app.run(`${A}.changeAppearance(${J(patch)}).then(() => ${FRAMES})`);
const DEFAULTS = { fontScale: 100, readingScale: null, codeScale: null, density: "default", readingWidth: "default", motion: "system" };
const NONE = { theme: null, accent: null, ui_font: null, reading_font: null, code_font: null, terminal_sync: null, custom_themes: null };
const reset = async (app) => {
  await device(app, DEFAULTS);
  await synced(app, NONE);
};
/** A length or a color as the page computes it, on an element made for it inside the app's frame. */
const computed = (prop, value, where = ".scr.pd") => `(() => { const e = document.createElement('i'); e.style.cssText = 'position:absolute;${prop}:${value}'; document.querySelector(${J(where)}).append(e); const v = getComputedStyle(e).getPropertyValue(${J(prop)}); e.remove(); return v; })()`;
const rgb = (hex) => `rgb(${[1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)).join(", ")})`;

export const CHECKS = [
  {
    name: "at the defaults nothing is written, and no added typeface is fetched",
    async run(app) {
      const got = await app.run(`({ attrs: [...document.documentElement.attributes].map((a) => a.name).filter((n) => /^data-u-(look|theme|accent|font|sized|density|width|motion|swap)/.test(n)), sheet: !!document.getElementById('pill-appearance'), fonts: performance.getEntriesByType('resource').map((r) => new URL(r.name).pathname).filter((p) => p.startsWith('/fonts/')) })`);
      assert.deepEqual([got.attrs, got.sheet], [[], false]);
      for (const f of got.fonts) assert.match(f, /InstrumentSans|JetBrainsMono/, f);
      assert.equal(await app.run(computed("font", "var(--u-t-ui)").replaceAll('"font"', '"font-size"')), "13px");
    },
  },
  {
    name: "text size: the app's and the boards' words both, code and reading each their own, a field under a finger never blown up to 16px",
    async run(app) {
      const size = (font) => app.run(`(() => { const e = document.createElement('i'); e.style.font = 'var(${font})'; document.querySelector('.scr.pd').append(e); const c = getComputedStyle(e); const v = c.fontSize + '/' + c.lineHeight; e.remove(); return v; })()`);
      await device(app, { fontScale: 125 });
      assert.deepEqual([await size("--u-t-ui"), await size("--t-ui"), await size("--u-t-read"), await size("--u-t-code"), await size("--u-t-small")], ["16.5px/25px", "16.5px/25px", "19px/30px", "16.5px/25px", "15px/20px"]);
      await device(app, { fontScale: 85, readingScale: 130, codeScale: 100 });
      assert.deepEqual([await size("--u-t-ui"), await size("--u-t-read"), await size("--u-t-code"), await size("--u-t-dock")], ["11px/17px", "19.5px/31px", "13px/20px", "10px/13px"]);
      if (app.touch) {
        const field = await app.run(`(() => { const e = document.createElement('input'); document.querySelector('.scr.pd').append(e); const v = parseFloat(getComputedStyle(e).fontSize); e.remove(); return v; })()`);
        assert.ok(field < 16, `a field at 85% is ${field}px`);
      }
      await device(app, DEFAULTS);
      assert.equal(await size("--u-t-ui"), "13px/20px");
    },
  },
  {
    name: "density: rows and targets move with it, a large text wins over a small row, a finger's target is never under 44px",
    async run(app) {
      const px = async (v) => parseFloat(await app.run(computed("height", `var(${v})`)));
      const at = {};
      for (const density of ["compact", "default", "comfortable"]) {
        await device(app, { density });
        at[density] = [await px("--u-tap"), await px("--u-row"), await px("--u-row-2")];
      }
      if (app.touch) for (const [k, [tap, row]] of Object.entries(at)) assert.ok(tap >= 44 && row >= 44, `${k}: ${tap}, ${row}`);
      else assert.deepEqual(at, { compact: [28, 28, 44], default: [32, 32, 48], comfortable: [36, 38, 56] });
      await device(app, { density: "compact", fontScale: 125 });
      const line = 25;
      assert.ok((await px("--u-row")) >= line + 8, "a row holds its words' line");
      await device(app, DEFAULTS);
    },
  },
  {
    name: "motion: Reduced and Full each win over the device, in style and in script, and System follows it",
    async run(app) {
      // Rules of both kinds from the built sheets: a token under `reduce`, and a transition under `no-preference`, which
      // the test marker on the root (`data-u-still`) would turn off.
      const look = `(() => {
        const root = document.documentElement; const still = root.hasAttribute('data-u-still'); root.removeAttribute('data-u-still');
        const box = document.createElement('div'); box.className = 'mot-probe'; box.innerHTML = '<button class="u-switch" aria-checked="true"><i></i></button>';
        document.querySelector('.scr.pd').append(box);
        const said = getComputedStyle(root).getPropertyValue('--u-move').trim();
        const token = Math.round(parseFloat(said) * (said.endsWith('ms') ? 1 : 1000));
        const slides = getComputedStyle(box.querySelector('i')).transitionDuration.split(',').some((d) => parseFloat(d) > 0.02);
        box.remove(); if (still) root.setAttribute('data-u-still', '');
        return { token, slides };
      })()`;
      const moves = { token: 220, slides: true };
      const stands = { token: 1, slides: false };
      for (const [asksLess, motion, want] of [[false, "system", moves], [true, "system", stands], [false, "reduced", stands], [true, "reduced", stands], [true, "full", moves], [false, "full", moves]]) {
        await app.reduce(asksLess);
        await device(app, { motion });
        assert.deepEqual(await app.run(look), want, `the device asks for ${asksLess ? "less" : "none"}, the member ${motion}`);
      }
      await app.reduce(false);
      await device(app, DEFAULTS);
    },
  },
  {
    name: "a palette reaches the app's own surfaces and the boards', Dark and Light, and leaves with nothing behind",
    async run(app) {
      const read = `(() => { const s = document.querySelector('.scr.pd'); const c = getComputedStyle(s); const v = (n) => { const e = document.createElement('i'); e.style.color = 'var(' + n + ')'; s.append(e); const x = getComputedStyle(e).color; e.remove(); return x; }; return { body: getComputedStyle(document.body).backgroundColor, frame: c.backgroundColor, u: v('--u-ground'), pd: v('--ground'), panel: v('--panel'), control: v('--control'), text: v('--text'), button: v('--button'), ok: v('--sw-on'), meta: document.querySelector('meta[name=theme-color]').content }; })()`;
      const mode = (await app.run("document.documentElement.dataset.mode")) === "ink" ? "dark" : "light";
      const NORD = { dark: ["#2E3440", "#3B4252", "#454E60", "#E6ECF7", "#A3BE8C"], light: ["#ECEFF4", "#E0E4EB", "#D4DAE5", "#2E3440", "#546C3E"] }[mode];
      const was = await app.run(read);
      await synced(app, { theme: "nord" });
      const now = await app.run(read);
      assert.deepEqual(now, { body: rgb(NORD[0]), frame: rgb(NORD[0]), u: rgb(NORD[0]), pd: rgb(NORD[0]), panel: rgb(NORD[1]), control: rgb(NORD[2]), text: rgb(NORD[3]), button: rgb(NORD[3]), ok: rgb(NORD[4]), meta: NORD[0] });
      await synced(app, { accent: "#FF0000" });
      const red = await app.run(read);
      assert.notEqual(red.button, now.button, "the primary fill takes the accent");
      assert.deepEqual([red.text, red.frame], [now.text, now.frame]);
      const caret = await app.run(`(() => { const e = document.createElement('input'); document.querySelector('.scr.pd').append(e); const v = getComputedStyle(e).caretColor; e.remove(); return v; })()`);
      assert.equal(caret, red.button);
      await synced(app, NONE);
      assert.deepEqual(await app.run(read), was);
    },
  },
  {
    name: "a palette changes in one step: no part of the page fades to it",
    async run(app) {
      const got = await app.run(`(async () => {
        const root = document.documentElement; root.removeAttribute('data-u-still');
        const box = document.createElement('div'); box.className = 'fade-probe'; box.style.cssText = 'transition:background-color 3s;background-color:var(--u-ground)';
        document.querySelector('.scr.pd').append(box); getComputedStyle(box).backgroundColor;
        await ${A}.changeAppearance({ theme: 'dracula' });
        // The page held up past the timer that lets go of the frame: no fade may start then either.
        for (const t = performance.now(); performance.now() - t < 350; );
        await new Promise((r) => setTimeout(r, 0));
        const v = [getComputedStyle(box).backgroundColor, getComputedStyle(document.body).backgroundColor, document.getAnimations().filter((a) => a.effect?.target === box).length];
        await ${FRAMES}; await new Promise((r) => setTimeout(r, 250));
        const left = root.hasAttribute('data-u-swap'); box.remove();
        return { v, left };
      })()`);
      assert.deepEqual([got.v[0], got.v[2], got.left], [got.v[1], 0, false]);
      await synced(app, NONE);
    },
  },
  {
    name: "a document that names Inter, Newsreader or a code face itself is not drawn in the app's file of it",
    async run(app) {
      const got = await app.run(`(async () => {
        const box = document.createElement('div'); box.style.cssText = 'position:absolute;font-size:40px';
        const names = ['Inter', 'Newsreader', 'Fira Code', 'IBM Plex Mono', 'Atkinson Hyperlegible Next'];
        for (const n of names) { const e = document.createElement('p'); e.textContent = 'Handgloves'; e.style.fontFamily = '"' + n + '", serif'; box.append(e); }
        document.querySelector('.scr.pd').append(box); box.getBoundingClientRect(); await ${FRAMES}; await document.fonts.ready; box.remove();
        const plain = (f) => f.family.replace(/["']/g, '');
        return { taken: [...document.fonts].map(plain).filter((f) => names.includes(f)), ours: [...new Set([...document.fonts].map(plain).filter((f) => f.startsWith('Pill ')))].length };
      })()`);
      assert.deepEqual(got, { taken: [], ours: 5 });
    },
  },
  {
    name: "a typeface is fetched from the app when it is chosen, and drawn",
    async run(app) {
      for (const [field, value, family, token] of [["ui_font", "inter", "Pill Inter", "--u-sans"], ["reading_font", "newsreader", "Pill Newsreader", "--u-read-font"], ["code_font", "ibm_plex_mono", "Pill IBM Plex Mono", "--u-mono"], ["code_font", "fira_code", "Pill Fira Code", "--u-mono"], ["ui_font", "atkinson", "Pill Atkinson Hyperlegible Next", "--pd-sans"]]) {
        await synced(app, { [field]: value });
        const got = await app.run(`(async () => { const e = document.createElement('i'); e.className = 'font-probe'; e.textContent = 'Handgloves'; e.style.cssText = 'position:absolute;font-size:40px;font-family:var(${token})'; document.querySelector('.scr.pd').append(e); const first = getComputedStyle(e).fontFamily.split(',')[0].replace(/"/g, ''); await document.fonts.load('40px "' + first + '"'); const ok = document.fonts.check('40px "' + first + '"'); e.remove(); return { first, ok, urls: performance.getEntriesByType('resource').map((r) => r.name).filter((n) => n.includes('.woff2') && !n.startsWith(location.origin)) }; })()`);
        assert.deepEqual(got, { first: family, ok: true, urls: [] }, `${field} ${value}`);
      }
      await synced(app, NONE);
    },
  },
  {
    name: "a reload opens in the member's own look: every frame from the first in the palette's ground, the size already set",
    async run(app) {
      await synced(app, { theme: "gruvbox" });
      await device(app, { fontScale: 116, motion: "reduced" });
      const mode = (await app.run("document.documentElement.dataset.mode")) === "ink" ? "#282828" : "#FBF1C7";
      await app.reload();
      const seen = await app.run("window.__looks");
      assert.ok(seen.length > 3, `${seen.length} frames seen`);
      assert.deepEqual([...new Set(seen)], [`${rgb(mode)} 1.16 reduced`], "never Pill Default first");
      assert.equal(await app.run(computed("font", "var(--u-t-ui)").replaceAll('"font"', '"font-size"')), "15px");
      await reset(app);
      assert.equal(await app.run("localStorage.getItem('pill.appearance.boot')"), null);
    },
  },
  {
    name: "another window of the app takes a device choice on at once",
    async run(app) {
      const got = await app.run(`(async () => {
        const f = document.createElement('iframe'); f.style.cssText = 'position:absolute;width:10px;height:10px;opacity:0'; f.src = '/site.webmanifest'; document.body.append(f);
        await new Promise((r) => (f.onload = r));
        f.contentWindow.localStorage.setItem('pill.appearance.device', JSON.stringify({ fontScale: 108, density: 'compact' }));
        await new Promise((r) => setTimeout(r, 300));
        const root = document.documentElement; const v = [root.style.getPropertyValue('--u-scale'), root.dataset.uDensity]; f.remove(); return v;
      })()`);
      assert.deepEqual(got, ["1.08", "compact"]);
      await reset(app);
    },
  },
];

/** Runs in every document before the page's own scripts: what each frame shows of the look, from the first with a body. */
export const WATCH = `
  globalThis.__PILL_TEST__ = true;
  window.__looks = [];
  (() => {
    let n = 0;
    const look = () => {
      const root = document.documentElement;
      // From the first frame with anything in the body to paint.
      if (document.body?.childElementCount && n++ < 40) window.__looks.push(getComputedStyle(document.body).backgroundColor + ' ' + root.style.getPropertyValue('--u-scale') + ' ' + (root.dataset.uMotion || ''));
      if (n < 40) requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  })();
`;
