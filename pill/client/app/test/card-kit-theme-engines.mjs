// Mini-apps of Pill's card kit (`kit: 1`) in the member's theme, in the running app, in Chromium and in WebKit (Safari, the
// PWA on iOS and iPadOS, the apps' own view), beside a card the app draws itself: a computer's 1440x900, an iPad's 834x1194
// and a phone's 390x844, Dark and Light, each on a device in the other mode, which is where a frame's ground goes wrong.
//   drawn   its ground (by what is painted), words, fields, chart and tabs are the native card's colours
//   live    another theme, then the other mode, then Pill Default, taken on with the page open: it follows, and keeps what
//           was typed in it
//   parent  a page that calls something of its own `parent` follows too, and hears nothing of it
//   sheet   Expand's, on a phone
//   lazy    a card far out of view, not loaded until the themes have changed, is drawn first in the one there is then
//   own     a page's own `:root` colours win over the theme; a mini-app without the kit has nothing of the theme's put in
//           it, and one written for both modes is drawn in the app's, on the card, in every theme and as the mode turns
//   night   a member's own theme with a dark ground named Light: read by the ground
//
//   node test/card-kit-theme-engines.mjs <out folder>     (ENGINES=chromium,webkit ONLY=desktop-dark; a build, pill-hub and the stand-in node)
//
// scripts/cards-browser-check.sh runs it with all it needs (`theme`). By hand, the engines come from playwright-core:
// `npx playwright-core install --with-deps chromium webkit` first, or PLAYWRIGHT_CORE names another's index.mjs. Writes pictures
// and notes.json. Exits 1 when a check failed, 2 when nothing could be measured.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { demoEnv, ephemeralTmpdir, parseAppPort } from "./browser.mjs";
import { kitCards } from "./card-kit-fixture.mjs";
import { BRIDGE, POLL, id, view, withKit } from "./cards-fixture.mjs";
import { V2, cardsV2 } from "./cards-v2-fixture.mjs";

const out = resolve(process.argv[2] ?? "card-kit-theme");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const ENGINES = (process.env.ENGINES ?? "chromium,webkit").split(",").filter(Boolean);
const FRAMES = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]];
const MOUSE = "primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4";
const FINGER = "primaryPointerType=2,availablePointerTypes=2,primaryHoverType=1,availableHoverTypes=1";
const NONE = { theme: null, accent: null, custom_themes: null };
const NIGHT = { ground: "#10141F", panel: "#181D2B", control: "#252C3F", text: "#E6EAF4", text_muted: "#A3ACC2", button: "#F5C542" };
const own = { ...NONE, theme: "custom:night", custom_themes: [{ id: "night", name: "Night both ways", base: "pill", dark: NIGHT, light: NIGHT }] };
const [SAVINGS, LOAN, NATIVE, OWN, PLAIN, PARENT, LAZY] = [72, 73, 2, 90, 91, 92, 93];
const made = (n, title, page, kit) => ({ card: view(n, "interactive_html", null, title), content: { kind: "interactive_html", title, caption: "", subcaption: "", summary: "", page, ...(kit ? { kit } : {}) } });
const CARDS = [
  cardsV2().find((c) => c.card.id === id(NATIVE)),
  ...kitCards().filter((c) => [id(SAVINGS), id(LOAN)].includes(c.card.id)),
  made(OWN, "Its own colours", withKit(`<style>:root{--text:rgb(1, 2, 3)}</style><p id="w">Words</p>`), 1),
  made(PLAIN, "A poll", POLL),
  made(PARENT, "A tree", withKit(`<div style="height:140px"><p>Words</p><p class="soft">Quiet</p></div><script>const parent = { name: "Root" }; window.heard = 0; addEventListener("message", (e) => { if (e.data && e.data.pillCard) window.heard++; });</script>`), 1),
];
/** First in the chat, with a long talk after it: too far up for either engine to load it before it is scrolled to. */
const FAR = made(LAZY, "Far up", withKit(`<p>Words</p><p class="soft">Quiet</p><script>window.first = getComputedStyle(document.body).color;</script>`), 1);
const TALK = Array.from({ length: 40 }, (_, i) => Array(8).fill(`Line ${i}`).join("\n\n"));
const notes = [];
const runs = [];

process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_REDPILL: "1", PILL_HUB_FEATURES: "appearance_customization" });
const pw = await import(process.env.PLAYWRIGHT_CORE ? pathToFileURL(resolve(process.env.PLAYWRIGHT_CORE)).href : "playwright-core");
const tmp = ephemeralTmpdir();
const dir = mkdtempSync(join(tmp, "pill-ckt-"));
const demo = spawn(process.execPath, [resolve(dirname(fileURLToPath(import.meta.url)), "../demo/run.mjs"), "--port", "0", "--dir", dir, "--threads", "0"], { env: demoEnv(tmp), stdio: ["ignore", "pipe", "pipe"] });
let log = "";
demo.stderr.on("data", (d) => (log += d));

const FRAME = (n) => `.iac [data-card="${id(n)}"] .iac-frame iframe`;
/** What a card the app draws has, each down to four bytes as the page paints it over the card. */
const PX = `const cv = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); const px = (...cs) => { cv.clearRect(0, 0, 1, 1); for (const c of cs) { cv.fillStyle = c; cv.fillRect(0, 0, 1, 1); } return [...cv.getImageData(0, 0, 1, 1).data].slice(0, 3).join(); };`;
const WANT = `(() => { ${PX} const e = document.createElement('i'); document.querySelector('.iac [data-card="${id(NATIVE)}"]').append(e); const of = (c) => { e.style.color = c; return getComputedStyle(e).color; }; const card = of('var(--u-panel)'); const o = { card: px(card), text: px(of('var(--u-text)')), soft: px(of('var(--u-text-2)')), raised: px(of('var(--u-control)')), well: px(card, of('var(--iac-well)')), blue: px(of('var(--c2-blue)')), wash: px(of('color-mix(in srgb, var(--c2-blue) calc(var(--c2-wash) * 100%), var(--u-panel))')), native: px(getComputedStyle(document.querySelector('.iac [data-card="${id(NATIVE)}"]')).backgroundColor) }; e.remove(); return o; })()`;
const GOT = (card) => `(() => { ${PX} const s = (q, p) => { const e = document.querySelector(q); return e && getComputedStyle(e)[p]; }; const of = (c) => c && px(c); const lit = (q) => s(q, 'backgroundColor'); return { text: of(getComputedStyle(document.body).color), soft: of(s('.soft', 'color')), well: of(s('pill-tabs', 'backgroundColor')) && px('rgb(${card})', lit('pill-tabs')), edges: [...document.querySelectorAll('pill-chart .edge')].map((e) => px(getComputedStyle(e).stroke)), washes: [...document.querySelectorAll('pill-chart .wash')].map((e) => px(getComputedStyle(e).fill)), field: of(lit('select')), primary: lit('button.primary') && [px(lit('button.primary')), px(s('button.primary', 'color'))], coarse: matchMedia('(pointer: coarse)').matches, light: matchMedia('(prefers-color-scheme: light)').matches }; })()`;
const lum = (c) => c.split(",").map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((s, v, i) => s + v * [0.2126, 0.7152, 0.0722][i], 0);
const contrast = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
const near = (a, b, by = 3) => !!a && !!b && a.split(",").every((v, i) => Math.abs(v - b.split(",")[i]) <= by);

async function run(engine, port, [name, width, height, touch], mode) {
  const tag = `${engine}-${name}-${mode}`;
  const device = mode === "dark" ? "light" : "dark";
  const blink = engine === "chromium";
  const browser = await pw[engine].launch(blink ? { args: [`--blink-settings=preferredColorScheme=${device === "dark" ? 0 : 1},${touch ? FINGER : MOUSE}`, "--font-render-hinting=none"] } : {});
  const miss = (what) => void notes.push(`${tag}: ${what}`);
  try {
    // Chromium forces Playwright's `colorScheme` on frames too, which no device does: there it is said at launch.
    const ctx = await browser.newContext({ viewport: { width, height }, deviceScaleFactor: 2, hasTouch: touch, isMobile: touch, colorScheme: blink ? null : device });
    await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
    const page = await ctx.newPage();
    page.on("pageerror", (e) => miss(`threw: ${String(e?.message ?? e).slice(0, 200)}`));
    page.on("console", (m) => m.type() === "error" && /Content.Security.Policy|refused/i.test(m.text()) && miss(`refused: ${m.text().slice(0, 200)}`));
    const js = (expr) => page.evaluate(expr);
    const until = (expr, ms = 20_000) => page.waitForFunction(expr, null, { timeout: ms, polling: 100 });
    const theme = async (patch, to = mode) => {
      await js(`(localStorage.setItem('pill.theme', ${J(to)}), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: ${J(to)}, storageArea: localStorage })), true)`);
      await js(`__pillAppearance.changeAppearance(${J(patch)}).then(() => true)`);
      const said = patch.theme === null ? null : patch.theme.startsWith("custom:") ? "custom" : patch.theme;
      await until(`document.documentElement.getAttribute('data-u-theme') === ${J(said)} && document.documentElement.dataset.mode === ${J(to === "dark" ? "ink" : "paper")}`);
      await wait(500);
    };
    const to = async (n, block = "center") => {
      for (let i = 0; i < 3; i++) (await js(`(document.querySelector('.iac [data-card="${id(n)}"]').scrollIntoView({ block: ${J(block)} }), true)`), await wait(350));
    };
    const inside = async (n) => (await page.$(FRAME(n))).contentFrame();
    const seen = async (at) => {
      const box = await js(`(() => { const r = document.querySelector('${at}').getBoundingClientRect(), l = document.querySelector('.iac-log').getBoundingClientRect(); return { x: r.x + r.width - 5, y: Math.max(r.y, l.y) + 40 }; })()`);
      const png = (await page.screenshot({ clip: { ...box, width: 2, height: 2 } })).toString("base64");
      return js(`(async () => { const at = document.createElement('canvas').getContext('2d'), img = new Image(); img.src = 'data:image/png;base64,${png}'; await img.decode(); at.drawImage(img, 0, 0); return [...at.getImageData(0, 0, 1, 1).data].slice(0, 3).join(); })()`);
    };
    /** Card `n` against what the app's own have: what is painted behind its words, and each of its colours. */
    const check = async (what, n = SAVINGS, tones = true) => {
      const want = await js(WANT);
      const got = await (await inside(n)).evaluate(GOT(want.card));
      const ground = await seen(FRAME(n));
      const bad = [];
      if (!near(ground, want.card)) bad.push(`its ground is painted ${ground}, the card's is ${want.card}`);
      if (contrast(got.text, ground) < 4.5) bad.push(`its words are ${contrast(got.text, ground).toFixed(1)}:1`);
      for (const k of ["text", "soft"]) if (got[k] !== want[k]) bad.push(`--${k} is ${got[k]}, not ${want[k]}`);
      if (got.field && got.field !== want.raised) bad.push(`a field is ${got.field}, not ${want.raised}`);
      if (got.primary && (got.primary[0] !== want.text || contrast(...got.primary) < 4.5)) bad.push(`its first button is ${got.primary}`);
      if (tones && got.well && !near(got.well, want.well, 1)) bad.push(`its tabs stand on ${got.well}, not ${want.well}`);
      if (tones && (!got.edges.includes(want.blue) || !got.washes.some((w) => near(w, want.wash, 1)))) bad.push(`its chart is ${got.edges} on ${got.washes}, not ${want.blue} on ${want.wash}`);
      if (want.native !== want.card) bad.push(`the native card is ${want.native}`);
      if (got.coarse !== touch) bad.push(`its pointer is ${got.coarse ? "coarse" : "fine"}`);
      runs.push({ tag, what, n, ground, want, got, bad });
      console.log(`${bad.length ? "FAIL" : "PASS"} ${tag} ${what} (${n}): ground ${ground}, words ${contrast(got.text, ground).toFixed(1)}:1${bad.length ? ` ${bad.join("; ")}` : ""}`);
      bad.forEach((b) => miss(`${what} (${n}): ${b}`));
    };
    const shot = (what) => page.screenshot({ path: join(out, `${tag}-${what}.png`) });

    await page.goto(`http://127.0.0.1:${port}/#/`);
    await until("typeof __pill !== 'undefined' && !!__pill.inApp && typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true && !!document.querySelector('.scr')", 60_000);
    // Drawn in it from the start.
    await theme({ ...NONE, theme: "solarized" });
    const at = Date.now();
    const messages = CARDS.map((c, i) => ({ message_id: `m${i}`, side: "in", text: "", at: at - (CARDS.length - i) * 60_000, card: { id: c.card.id, title: c.card.title, view: c.card } }));
    const before = (i) => at - (CARDS.length + TALK.length + 1 - i) * 60_000;
    messages.unshift({ message_id: "far", side: "in", text: "", at: before(0), card: { id: FAR.card.id, title: FAR.card.title, view: FAR.card } }, ...TALK.map((text, i) => ({ message_id: `t${i}`, side: "in", text, at: before(i + 1) })));
    await js(`__pill.inApp.cards(${J({ cards: [FAR, ...CARDS], features: V2 })})`);
    await js(`__pill.inApp.standIn(${J({ feed: { rev: 9, thread: "thr_stand_in", typing: false, reactions: {}, messages } })})`);
    await js(`__pill.go(${J({ project: null, screen: { kind: "in-app" } })})`);
    await until(`document.querySelectorAll('.iac .iac-frame iframe').length === ${CARDS.length} && !document.querySelector('.iac-card.wait')`);
    for (const n of [LOAN, OWN, PLAIN, PARENT, SAVINGS]) (await to(n), await wait(700));
    await check("solarized");
    await to(SAVINGS, "end");
    await shot("solarized-savings");
    await to(LOAN);
    await check("solarized", LOAN);
    await shot("solarized-loan");
    if (name === "phone") {
      const sheet = ".iac-card-sheet .iac-frame iframe";
      await js(`(document.querySelector('.iac [data-card="${id(LOAN)}"] .iac-frame-more').click(), true)`);
      await until(`!!document.querySelector('${sheet}')`);
      await wait(1500);
      const want = await js(WANT);
      const got = await (await (await page.$(sheet)).contentFrame()).evaluate(GOT(want.card));
      const ground = await seen(sheet);
      const bad = near(ground, want.card) && got.text === want.text && got.soft === want.soft && got.field === want.raised ? "" : `ground ${ground}, not ${want.card}; ${J(got)}`;
      console.log(`${bad ? "FAIL" : "PASS"} ${tag} solarized, expanded (${LOAN}): ground ${ground}, words ${contrast(got.text, ground).toFixed(1)}:1 ${bad}`);
      if (bad) miss(`expanded: ${bad}`);
      await shot("solarized-loan-expanded");
      await js(`(document.querySelector('.iac-card-sheet .u-sheet-x').click(), true)`);
      await until(`!document.querySelector('.iac-card-sheet')`);
    }

    // Its own colours are its own; a page without the kit has nothing put in it.
    const words = await (await inside(OWN)).evaluate("getComputedStyle(document.getElementById('w')).color");
    if (words !== "rgb(1, 2, 3)") miss(`a page's own colour lost to the theme's: ${words}`);
    // What holds a page to its frame's scheme aside (src/chat/frameScheme.ts).
    const handed = await js(`__pillFrameDoc(document.querySelector('${FRAME(PLAIN)}'))`);
    const from = POLL.indexOf(BRIDGE);
    if (!/^<script>(?:(?!<\/script>)[^])*<\/script>$/.test(handed.slice(from, handed.length - POLL.length + from)) || !handed.startsWith(POLL.slice(0, from)) || !handed.endsWith(POLL.slice(from))) miss("a mini-app without the kit was not handed as it came");
    /** One without the kit, written for both modes: on the card, in the ground's own tone, whatever the device's. */
    const plain = async (what) => {
      await to(PLAIN);
      const want = await js(WANT);
      const got = await (await inside(PLAIN)).evaluate(`(() => { ${PX} return { text: px(getComputedStyle(document.body).color), well: px(getComputedStyle(document.querySelector('button')).backgroundColor) }; })()`);
      const ground = await seen(FRAME(PLAIN));
      const bad = near(ground, want.card) && contrast(got.text, ground) >= 7 && contrast(got.text, got.well) >= 7 ? "" : `on ${ground}, not ${want.card}; ${J(got)}`;
      console.log(`${bad ? "FAIL" : "PASS"} ${tag} ${what}, without the kit (${PLAIN}): ground ${ground}, words ${contrast(got.text, ground).toFixed(1)}:1 ${bad}`);
      if (bad) miss(`${what}, without the kit: ${bad}`);
    };
    await plain("solarized");

    // Taken on with the page open, something set in it.
    await to(SAVINGS);
    const frame = await inside(SAVINGS);
    await frame.evaluate("(() => { const m = document.getElementById('m'); m.value = 7500; m.dispatchEvent(new Event('input', { bubbles: true })); window.__kept = 1; })()");
    const steps = [["catppuccin", { ...NONE, theme: "catppuccin" }, mode], ["catppuccin, the other mode", { ...NONE, theme: "catppuccin" }, device], ["Pill Default, the other mode", NONE, device], ["Pill Default", NONE, mode], ["high contrast", { ...NONE, theme: "high-contrast" }, mode], ["an accent", { ...NONE, theme: "catppuccin", accent: "indigo" }, mode]];
    for (const [what, patch, m] of steps) {
      await theme(patch, m);
      await check(what);
      const kept = await frame.evaluate("[window.__kept, document.getElementById('m').value, document.getElementById('mo').textContent].join()").catch((e) => String(e.message));
      if (kept !== "1,7500,AED 7,500") miss(`${what}: the page was loaded anew (${kept})`);
      if (what === "catppuccin") (await to(SAVINGS, "end"), await shot("catppuccin-savings"), await to(SAVINGS));
      if (what.startsWith("catppuccin")) {
        await to(PARENT);
        await check(`${what}, a page with a \`parent\` of its own`, PARENT, false);
        const heard = await (await inside(PARENT)).evaluate("[parent.name, window.heard].join()");
        if (heard !== "Root,0") miss(`${what}: the page with a \`parent\` of its own heard of it (${heard})`);
        await to(SAVINGS);
      }
      if (what.startsWith("Pill Default")) (await plain(what), await to(SAVINGS));
      if (what === "Pill Default") (await to(SAVINGS, "end"), await shot("pill-savings"), await to(SAVINGS));
    }
    // By the ground's tone: the data's hues are the kit's own for a dark ground there, a native card's for its mode's name.
    await theme(own);
    await check("a dark ground both ways", SAVINGS, mode === "dark");
    await plain("a dark ground both ways");
    await to(SAVINGS, "end");
    if (name === "phone") await shot("night-savings");
    await to(LOAN);
    await check("a dark ground both ways", LOAN, false);
    // Never scrolled to until now, six themes and two modes after its frame was made.
    const early = await (await inside(LAZY)).evaluate("window.first ?? null");
    if (early !== null) miss(`the card far up was loaded before it was scrolled to (${early}): nothing is said of its first theme`);
    await to(LAZY);
    await (await inside(LAZY)).waitForFunction("!!window.first");
    await wait(700);
    const [first, text] = [await (await inside(LAZY)).evaluate(`(() => { ${PX} return px(window.first); })()`), (await js(WANT)).text];
    console.log(`${first === text ? "PASS" : "FAIL"} ${tag} scrolled to at last (${LAZY}): first drawn in ${first}, the theme's words are ${text}`);
    if (first !== text) miss(`the card far up was first drawn in ${first}, not ${text}`);
    await check("scrolled to at last", LAZY, false);
  } finally {
    await browser.close().catch(() => {});
  }
}

let code = 2;
try {
  const port = await new Promise((res, rej) => {
    let said = "";
    demo.stdout.on("data", (d) => {
      said += d;
      const p = parseAppPort(said);
      if (p) res(p);
    });
    demo.on("exit", (c) => rej(new Error(`the demo stopped (${c}): ${log.slice(-2000)}`)));
    setTimeout(() => rej(new Error(`the demo said no port in 90s: ${log.slice(-2000)}`)), 90_000).unref();
  });
  for (const engine of ENGINES) for (const f of FRAMES) for (const mode of ["dark", "light"]) if (!process.env.ONLY || process.env.ONLY === `${f[0]}-${mode}`) await run(engine, port, f, mode).catch((e) => notes.push(`${engine}-${f[0]}-${mode}: ${String(e?.message ?? e).slice(0, 600)}`));
  code = notes.length ? 1 : 0;
} catch (e) {
  notes.push(String(e?.message ?? e));
  console.error(e);
} finally {
  demo.kill("SIGTERM");
  await wait(800);
  rmSync(dir, { recursive: true, force: true });
  writeFileSync(join(out, "notes.json"), J({ notes, runs }, null, 2));
}
console.log(J({ notes }, null, 1));
process.exit(code);
