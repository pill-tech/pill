// Settings' long lists of models in a browser: 460 on a provider's page and on pill-router's, 200 on a harness's (the most
// one provider serves), 150 on one on several sources. Only the rows near the screen are on the page, no frame of a scroll shows a bare spacer, the row
// being read stays put as rows are met from below, an open editor and the keyboard's place outlive a scroll away, a
// switch redraws its own row alone; and how long each thing takes. On a real hub (demo/run.mjs) with stand-in providers.
//
//   CHROME=… node test/model-lists-perf.mjs <folder> [--dist <built app>] [--measure] [--against <facts.json>] [--slow 4] [--only desktop] [--engine webkit]
//
// --measure: times and facts alone, nothing held to (an app built before the lists were windowed). --against: the rows on
// screen stand where that run's facts.json has them. --only: one size. --engine webkit: read in Playwright's WebKit
// (PLAYWRIGHT_DIR, a folder where `npm i playwright` ran), the hub and its app as ever: every iPhone and iPad's. Writes <folder>/*.png and facts.json; exits 1 when a check failed.

import { execFile, execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { openApp } from "./browser.mjs";
import { long, routerStandIn, standIns } from "./provider-stand-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const arg = (name) => (process.argv.includes(`--${name}`) ? process.argv[process.argv.indexOf(`--${name}`) + 1] : "");
const out = resolve(process.argv[2] ?? "shots/model-lists");
const MEASURE = process.argv.includes("--measure");
const SLOW = Number(arg("slow")) || 1;
const WEBKIT = arg("engine") === "webkit";
const against = arg("against") ? JSON.parse(readFileSync(arg("against"), "utf8")) : null;
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const MOST = 45;
const N = 460;
const DESK = { name: "desktop", width: 1440, height: 900 };
const TABLET = { name: "tablet", width: 834, height: 1194, finger: true };
const PHONE = { name: "phone", width: 390, height: 844, finger: true };
const KEYS = { name: "phone-keyboard", width: 390, height: 460, finger: true };
const failures = [];
const times = {};
const facts = {};
const ok = (what, yes) => {
  console.log(`${yes ? "ok  " : MEASURE ? "--  " : "FAIL"} ${what}`);
  if (!yes && !MEASURE) failures.push(what);
};

/** `app` read in WebKit: what is asked of its page below, asked of one there. A size named with its theme is a device of its own. */
async function inWebkit(app) {
  const browser = await createRequire(join(resolve(process.env.PLAYWRIGHT_DIR ?? "."), "package.json"))("playwright").webkit.launch();
  console.log(`webkit ${browser.version()}`);
  const said = [];
  let page = null;
  const does = {
    "Page.navigate": ({ url }) => page.goto(url),
    "Page.captureScreenshot": async () => ({ data: (await page.screenshot()).toString("base64") }),
    "Input.insertText": ({ text }) => page.keyboard.insertText(text),
    "Input.dispatchKeyEvent": ({ type, key }) => (type === "keyUp" ? page.keyboard.up(key) : page.keyboard.down(key)),
    "Input.dispatchMouseEvent": ({ type, x, y, deltaY }) => (type === "mouseWheel" ? page.mouse.wheel(0, deltaY) : type === "mousePressed" ? page.mouse.down() : type === "mouseReleased" ? page.mouse.up() : page.mouse.move(x, y)),
  };
  return {
    hub: app.hub,
    port: app.port,
    said,
    send: (name, args) => does[name](args),
    run: (expression) => page.evaluate(expression),
    until: (expression, timeout = 10_000) => page.waitForFunction(expression, null, { timeout, polling: 50 }),
    async frame(d, anew) {
      if (!anew) return page.setViewportSize({ width: d.width, height: d.height });
      await page?.context().close();
      const ctx = await browser.newContext({ viewport: { width: d.width, height: d.height }, deviceScaleFactor: 1, hasTouch: !!d.finger, isMobile: d.width <= 600, reducedMotion: "reduce" });
      await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
      page = await ctx.newPage();
      page.on("pageerror", (e) => said.push({ level: "error", text: `${e}` }));
      page.on("console", (m) => m.type() === "error" && said.push({ level: "error", text: m.text() }));
    },
    close: async () => (await browser.close(), await app.close()),
  };
}

/** What the page is asked, put there once a page load. */
const KIT = `(() => {
  const frame = () => new Promise((r) => requestAnimationFrame(() => r()));
  const two = async () => { await frame(); await frame(); };
  const rows = () => [...document.querySelectorAll('.us-page li[data-model]')];
  /** What scrolls the list: the box with the furthest to go, as one in it may have a pixel or two over. */
  const pane = () => { let [box, far] = [document.scrollingElement, 1]; for (let e = document.querySelector('.us-page li[data-model]')?.parentElement; e && e !== document.body; e = e.parentElement) if (/auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight - e.clientHeight > far) [box, far] = [e, e.scrollHeight - e.clientHeight]; return box; };
  const touch = (type) => { const on = rows()[0], one = { identifier: 1, target: on, clientX: 200, clientY: 300, pageX: 200, pageY: 300 }; on.dispatchEvent(Object.assign(new Event(type, { bubbles: true }), { touches: type === 'touchstart' ? [one] : [], targetTouches: [], changedTouches: [one] })); };
  /** How much of the screen is a bare spacer (px). */
  const bare = () => { const p = pane().getBoundingClientRect(); return Math.max(0, ...[...document.querySelectorAll('.us-page .acx-vpad')].map((e) => { const b = e.getBoundingClientRect(); return Math.min(b.bottom, p.bottom, innerHeight) - Math.max(b.top, p.top, 0); })); };
  const place = (key) => document.querySelector('.us-page li[data-model="' + CSS.escape(key) + '"]')?.getBoundingClientRect().top;
  const shown = () => rows().filter((e) => { const b = e.getBoundingClientRect(); return b.bottom > 60 && b.top < innerHeight; }).map((e) => { const b = e.getBoundingClientRect(); const s = e.querySelector('[role=switch]').getBoundingClientRect(); return [e.dataset.model, b.top, b.left, b.width, b.height, s.right, s.top].map((v) => typeof v === 'number' ? Math.round(v * 10) / 10 : v); });
  /** Scrolled \`by\` a frame until \`to\`: the most rows on the page, the barest frame, the frames' times, the biggest jump of a row beyond the scroll. */
  const scroll = async (by, to, most = 4000) => {
    // WebKit's touch emulation leaves \`maxTouchPoints\` at 0: the first touch says there is a finger.
    if (window.__finger && !navigator.maxTouchPoints) for (const t of ['touchstart', 'touchend']) touch(t);
    const p = pane(); let [max, blank, jump] = [0, 0, 0]; const took = []; let t = performance.now();
    for (let i = 0; i < most; i++) {
      if (by > 0 ? p.scrollTop >= to - 1 : p.scrollTop <= to + 1) break;
      const was = p.scrollTop;
      const at = new Map(rows().map((e) => [e.dataset.model, e.getBoundingClientRect().top]));
      const read = shown().map(([key]) => key);
      p.scrollTop = by > 0 ? Math.min(was + by, to) : Math.max(was + by, to);
      const moved = p.scrollTop - was;
      if (!moved) break;
      await two();
      const now = performance.now(); took.push((now - t) / 2); t = now;
      for (const e of rows()) { const b = e.getBoundingClientRect(); if (at.has(e.dataset.model) && b.bottom > 0 && b.top < innerHeight) jump = Math.max(jump, Math.abs(at.get(e.dataset.model) - moved - b.top)); }
      // None of what was on screen is there still, nor was it scrolled off: the page went somewhere else altogether.
      if (read.length > 3 && Math.abs(by) < innerHeight / 2) { const now = new Set(shown().map(([key]) => key)); if (!read.some((key) => now.has(key))) jump = 1e6; }
      max = Math.max(max, rows().length); blank = Math.max(blank, bare());
    }
    took.sort((a, b) => a - b);
    return { max, blank, jump, frames: took.length, median: took[took.length >> 1], p95: took[Math.floor(took.length * 0.95)], slowest: took.at(-1), end: p.scrollTop };
  };
  /** Until the scroll has stood still for longer than the list waits before it gives back what it held. */
  const settled = async () => {
    const p = pane();
    for (let [was, since] = [p.scrollTop, performance.now()], end = since + 15000; performance.now() < Math.min(end, since + 700); await frame()) if (p.scrollTop !== was) [was, since] = [p.scrollTop, performance.now()];
  };
  window.__k = { settled, frame, two, rows, pane, bare, place, shown, scroll };
  return true;
})()`;

async function world(features, run) {
  const stand = await standIns();
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features, PILL_MODELS_DEV_URL: stand.dev });
  const chrome = await openApp({ bare: true, width: 1440, height: 900, hover: true, scale: 2, webgl: true, quiet: true, listen: true, stallMs: 120_000, dist: arg("dist") });
  const app = WEBKIT ? await inWebkit(chrome) : chrome;
  const hub = async (name, args) => {
    const { stdout } = await promisify(execFile)(HUB, ["cmd", name, J(args), "--data", app.hub], { timeout: 120_000 }).catch((e) => ({ stdout: J({ ok: false, why: `${e.stderr || e.stdout || e.message}` }) }));
    const got = JSON.parse(stdout);
    if (got.ok === false) throw new Error(`${name}: ${J(got).slice(0, 500)}`);
  };
  const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub], { maxBuffer: 1 << 28 }).toString()).result.map((r) => r.row);
  const w = {
    app, hub, rows, stand,
    settle: async (what, yes) => {
      for (let i = 0; i < 150; i++) {
        if (yes()) return;
        await wait(200);
      }
      throw new Error(`never settled: ${what}`);
    },
    d: DESK, theme: "dark",
    async frame(d, theme = w.theme) {
      const anew = arguments.length > 1;
      Object.assign(w, { d, theme });
      if (WEBKIT) return app.frame(d, anew);
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", d.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      const m = (name, value) => ({ name, value });
      await app.send("Emulation.setEmulatedMedia", { features: [...(d.finger ? [m("hover", "none"), m("pointer", "coarse"), m("any-hover", "none"), m("any-pointer", "coarse")] : [m("hover", "hover"), m("pointer", "fine")]), m("prefers-reduced-motion", "reduce")] });
    },
    async open(hash, ready) {
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${w.theme === "light" ? "paper" : "ink"}${hash}` });
      await app.until(`typeof __pill !== 'undefined' && !!(${ready})`, 60_000);
      await app.run(`document.fonts.ready.then(() => true)`);
      await app.run(KIT);
      await app.run(`window.__finger = ${!!w.d.finger}`);
      await wait(700);
    },
    async shot(name) {
      await wait(350);
      writeFileSync(join(out, `${name}-${w.d.name}-${w.theme}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    },
    time(what, ms) {
      (times[`${what}, ${w.d.name}`] ??= []).push(Math.round(ms * 10) / 10);
    },
    /** The rows on screen, against the other run's. */
    async same(what) {
      const key = `${what} ${w.d.name} ${w.theme}`;
      facts[key] = await app.run(`__k.shown()`);
      if (!against) return;
      // "Checked just now" and "1 min ago" may wrap apart over the list and move all of it: said, and the rows on both
      // screens held to where they stand to each other.
      const both = (a, b) => a.filter(([k]) => b.some(([o]) => o === k));
      const from = (l) => l.map(([k, top, left, width, height, right, sw]) => [k, Math.round((top - l[0][1]) * 10) / 10, left, width, height, right, Math.round((sw - top) * 10) / 10]);
      const [was, now] = [both(against[key] ?? [], facts[key]), both(facts[key], against[key] ?? [])];
      const by = was.length ? Math.round((now[0][1] - was[0][1]) * 10) / 10 : 0;
      const as = was.length >= facts[key].length - 1 && J(from(was)) === J(from(now));
      ok(`${key}: ${now.length} of the ${facts[key].length} rows on screen stand as before${by ? ` (the whole list ${by} px from there)` : ""}`, as);
      if (!as) console.log(`     was ${J(against[key])?.slice(0, 500)}\n     now ${J(facts[key]).slice(0, 500)}`);
    },
  };
  try {
    await run(w);
    const errors = (app.said ?? []).filter((s) => s.level === "error" || /ResizeObserver/.test(s.text ?? "")).map((s) => s.text);
    ok(`the page said no error (${errors.slice(0, 3).join(" | ")})`, !errors.length);
  } catch (e) {
    writeFileSync(join(out, `failed-${w.d.name}-${w.theme}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    failures.push(`${w.d.name} ${w.theme}: ${e.stack}`);
    console.log(`FAIL ${w.d.name} ${w.theme}: ${e.stack}`);
  } finally {
    await app.close();
    stand.close();
  }
}

const PROVIDER = "#/settings/models/provider/OpenRouter";
const some = `document.querySelector('.us-page li[data-model]')`;
const run = (w, f, ...a) => w.app.run(`(${f})(${a.map((x) => J(x)).join(", ")})`);

/**
 * How far a row may move by more than a scroll of `step` (px). Not at all where the scroll itself can be put right: in Chrome,
 * and with no touch screen. Under a finger on an iPhone or iPad it is never written to, and what the rows came out other than
 * guessed goes into how fast they move.
 */
const jumpOf = (w, step, share = 0.1) => (WEBKIT && w.d.finger ? Math.max(1.5, step * share) : 1.5);

/** A provider's page of 460: the whole of it. */
async function provider(w) {
  const { app } = w;
  const say = `${w.d.name} ${w.theme}`;
  await w.open("#/settings/models", `document.querySelector('[data-provider="OpenRouter"]')`);
  if (SLOW > 1) await app.send("Emulation.setCPUThrottlingRate", { rate: SLOW });
  const opened = await run(w, async (hash) => { const t = performance.now(); location.hash = hash; while (!document.querySelector(".us-page li[data-model]")) await __k.frame(); await __k.two(); return performance.now() - t; }, PROVIDER);
  w.time("open the page", opened);
  await wait(900);
  const first = await run(w, () => ({ rows: __k.rows().length, bare: __k.bare(), said: document.querySelector(".us-page .u-set-note")?.textContent, set: __k.rows()[0].getAttribute("aria-setsize") }));
  ok(`${say}: ${first.rows} rows on the page as it opens`, first.rows <= MOST && first.rows >= 8 && first.bare <= 0);
  ok(`${say}: it says how many there are (${first.said}; ${first.set})`, / of 460 on/.test(first.said) && first.set === "460");
  await w.same("top");
  await w.shot("provider-top");

  // Down to the end, a flick's pace; then the end itself.
  const down = await run(w, () => __k.scroll(160, 1e9));
  w.time("a frame of a scroll (p95)", down.p95);
  w.time("a frame of a scroll (slowest)", down.slowest);
  ok(`${say}: scrolled to the end, ${down.max} rows at most, nothing bare, nothing jumped (${J(down)})`, down.max <= MOST && down.blank <= 0 && down.jump < 1.5);
  await wait(500);
  const end = await run(w, () => { const last = __k.rows().at(-1), add = document.querySelector(".us-page .acx-addrow"); const a = add.getBoundingClientRect(); return { gap: a.top - last.getBoundingClientRect().bottom, line: getComputedStyle(add).borderTopWidth, seen: a.top < innerHeight && a.bottom > 0, field: !!add.querySelector("input") }; });
  ok(`${say}: Add a model is right under the last row (${J(end)})`, Math.abs(end.gap) < 1 && end.field);
  await run(w, () => void document.querySelector(".us-page .acx-addrow").scrollIntoView({ block: "center" }));
  await wait(500);
  ok(`${say}: and in sight`, await run(w, () => { const b = document.querySelector(".us-page .acx-addrow").getBoundingClientRect(); return b.top >= 0 && b.bottom <= innerHeight; }));
  await w.same("end");
  await w.shot("provider-end");

  // Fresh, jumped to the middle: no row over it was ever measured, and it is read upwards from there.
  await w.open(PROVIDER, some);
  const middle = await run(w, async () => { const p = __k.pane(), to = Math.round(p.scrollHeight * 0.6); p.scrollTop = to; await __k.two(); const [key, at] = __k.shown()[2]; let moved = 0; for (let i = 0; i < 60; i++) { await __k.frame(); moved = Math.max(moved, Math.abs(__k.place(key) - at)); } return { rows: __k.rows().length, bare: __k.bare(), moved, off: Math.abs(p.scrollTop - to) / p.scrollHeight }; });
  // The rows stay put; how far down the page that is comes out as they are measured, not as guessed.
  ok(`${say}: jumped to the middle, the rows there stay, nothing bare (${J(middle)})`, middle.rows <= MOST && middle.bare <= 0 && middle.moved < 1.5 && middle.off < 0.1);
  await w.shot("provider-middle");
  const up = await run(w, async () => { const p = __k.pane(); return __k.scroll(-90, p.scrollTop - 5000); });
  ok(`${say}: read upwards over rows never drawn before, none jumped (${J(up)})`, up.jump < jumpOf(w, 90) && up.blank <= 0 && up.max <= MOST);
  const still = await run(w, async () => { const row = __k.shown()[2][0]; const at = __k.place(row); let off = 0; const t = performance.now(); while (performance.now() - t < 900) { await __k.frame(); off = Math.max(off, Math.abs(__k.place(row) - at)); } return off; });
  ok(`${say}: and at rest nothing moves (${still})`, still < 1.5);
  const top = await run(w, async () => { const r = await __k.scroll(-240, 0); await __k.two(); return { ...r, over: document.querySelector(".us-page .acx-ml").firstElementChild.dataset.model ?? "" }; });
  ok(`${say}: back at the top the first row is first, none jumped on the way (${J(top)})`, !!top.over && top.blank <= 0 && top.jump < jumpOf(w, 240));

  // A switch in the middle of it: itself alone.
  await run(w, async () => { const p = __k.pane(); p.scrollTop = 6000; await __k.two(); });
  await wait(500);
  const pressed = await run(w, async () => {
    const row = __k.rows().find((e) => e.getBoundingClientRect().top > innerHeight / 3);
    const s = row.querySelector("[role=switch]"), was = s.getAttribute("aria-checked"), at = row.getBoundingClientRect().top;
    const others = new Set(), what = {};
    const o = new MutationObserver((l) => l.forEach((m) => { const li = (m.target.closest ? m.target : m.target.parentElement)?.closest("li[data-model]"); if (!li || li === row) return; others.add(li.dataset.model); const k = `${m.type} ${m.attributeName ?? ""} ${m.target.nodeName}.${m.target.className ?? ""}`; what[k] = (what[k] ?? 0) + 1; }));
    o.observe(document.querySelector(".us-page .acx-ml"), { subtree: true, childList: true, attributes: true, characterData: true });
    const t = performance.now(); s.click(); await __k.frame(); const flipped = s.getAttribute("aria-checked") !== was; await __k.frame(); const ms = performance.now() - t;
    let moved = 0; for (let i = 0; i < 60; i++) { await __k.frame(); moved = Math.max(moved, Math.abs(row.getBoundingClientRect().top - at)); }
    o.disconnect();
    return { key: row.dataset.model, ms, flipped, moved, others: others.size, what, on: was !== "true" };
  });
  w.time("press a switch", pressed.ms);
  ok(`${say}: a switch pressed moves at once, in place, no other row touched (${J(pressed)})`, pressed.flipped && pressed.moved < 1.5 && !pressed.others);
  await w.settle("the switch at the hub", () => !!w.rows("account").find((a) => a.name === "OpenRouter").catalog.models[pressed.key].enabled === pressed.on);

  // Its editor, open and typed in, outlives a scroll away and back.
  const editing = await run(w, async (key) => {
    const row = () => document.querySelector(`.us-page li[data-model="${CSS.escape(key)}"]`);
    row().querySelector("button[aria-expanded]").click();
    await __k.two();
    const field = row().querySelector(".acx-edit input:not([type=checkbox])");
    field.focus();
    field.value = "123456";
    field.dispatchEvent(new InputEvent("input", { bubbles: true }));
    await __k.two();
    return { open: !!field, ring: row().querySelector("button[aria-expanded]").getAttribute("aria-expanded") };
  }, pressed.key);
  ok(`${say}: an editor opens in the middle of the list (${J(editing)})`, editing.open && editing.ring === "true");
  await w.shot("provider-editor");
  const kept = await run(w, async (key) => {
    const p = __k.pane(), from = p.scrollTop, field = document.querySelector(".us-page .acx-edit input:not([type=checkbox])");
    p.scrollTop = from + 9000; for (let i = 0; i < 6; i++) await __k.frame();
    const away = { rows: __k.rows().length, bare: __k.bare(), focus: document.activeElement === field };
    p.scrollTop = from; for (let i = 0; i < 6; i++) await __k.frame();
    const now = document.querySelector(".us-page .acx-edit input:not([type=checkbox])");
    const after = { same: now === field, value: now?.value, focus: document.activeElement === field };
    document.querySelector(`.us-page li[data-model="${CSS.escape(key)}"] button[aria-expanded]`).click();
    return { away, after };
  }, pressed.key);
  ok(`${say}: scrolled away and back it is as it was left (${J(kept)})`, kept.after.same && kept.after.value === "123456" && kept.away.focus && kept.after.focus && kept.away.rows <= MOST && kept.away.bare <= 0);

  // The search, a letter each 40 ms, on a phone with its keyboard up.
  if (w.d === PHONE) await w.frame(KEYS);
  await run(w, async () => { __k.pane().scrollTop = 0; await __k.two(); document.querySelector(".us-page input[type=search]").focus(); });
  await run(w, () => { window.__f = { worst: 0, on: true }; let t = performance.now(); const tick = () => { const n = performance.now(); __f.worst = Math.max(__f.worst, n - t); t = n; if (__f.on) requestAnimationFrame(tick); }; requestAnimationFrame(tick); });
  let echo = true;
  for (const [i, c] of [..."juniper-3"].entries()) {
    await app.send("Input.insertText", { text: c });
    echo &&= (await app.run(`document.querySelector('.us-page input[type=search]').value`)) === "juniper-3".slice(0, i + 1);
    await wait(40);
  }
  const want = long().filter((m) => m.includes("juniper-3")).length;
  await app.until(`__k.rows().length === ${want}`, 5000).catch(() => {});
  const typed = await run(w, () => ((__f.on = false), { worst: __f.worst, rows: __k.rows().length, pads: document.querySelectorAll(".us-page .acx-vpad").length }));
  w.time("the slowest frame as nine letters are typed", typed.worst);
  ok(`${say}: searched, ${typed.rows} of ${want} found, each letter shown as typed`, typed.rows === want && !typed.pads && echo);
  await w.same("found");
  await w.shot("provider-search");
  const cleared = await run(w, async () => { const f = document.querySelector(".us-page input[type=search]"); const t = performance.now(); f.value = ""; f.dispatchEvent(new InputEvent("input", { bubbles: true })); await __k.two(); return { ms: performance.now() - t, rows: __k.rows().length, bare: __k.bare() }; });
  w.time("clear the search", cleared.ms);
  ok(`${say}: cleared, the list is back at once (${J(cleared)})`, cleared.rows >= 8 && cleared.rows <= MOST && cleared.bare <= 0);
  await run(w, () => { const f = document.querySelector(".us-page input[type=search]"); f.value = "no such model"; f.dispatchEvent(new InputEvent("input", { bubbles: true })); });
  await wait(300);
  ok(`${say}: nothing found is said so`, await run(w, () => !__k.rows().length && /No model called/.test(document.querySelector(".us-page").innerText)));
  if (w.d === KEYS) await w.frame(PHONE);
  if (SLOW > 1) await app.send("Emulation.setCPUThrottlingRate", { rate: 1 });
}

/** The provider's 460 in the order they are listed in. */
async function listedIn(w) {
  await w.open(PROVIDER, some);
  return run(w, async () => { const p = __k.pane(), at = []; for (let was = -1; p.scrollTop !== was; ) { was = p.scrollTop; for (const e of __k.rows()) at[e.getAttribute("aria-posinset") - 1] = e.dataset.model; p.scrollTop += 700; await __k.two(); } return at; });
}

/** Its rows in groups, sixty short and sixty tall in turn, so none over the screen are as high as those met last. */
async function grouped(w) {
  const say = `grouped ${w.d.name} ${w.theme}`;
  for (const part of [0.6, 0.3, 0.12]) {
    await w.open(PROVIDER, some);
    const up = await run(w, async (part) => { const p = __k.pane(), at = __k.place(__k.rows()[0].dataset.model), first = __k.rows()[0].dataset.model; p.scrollTop = Math.round(p.scrollHeight * part); await __k.two(); await __k.two(); const r = await __k.scroll(-240, 0); await __k.two(); const off = Math.abs(__k.place(first) - at); await new Promise((r) => setTimeout(r, 500)); return { ...r, off, rested: Math.abs(__k.place(first) - at) }; }, part);
    ok(`${say}: jumped to ${part} and read up to the top with no rest, the first row at its place, nothing bare, none jumped (${J(up)})`, up.jump < jumpOf(w, 240, 0.4) && up.blank <= 0 && up.max <= MOST + 2 && up.off < 1.5 && up.rested < 1.5);
  }
  for (const by of ["editor", "keyboard"])
    for (const way of [60, -60]) {
      await w.open(PROVIDER, some);
      const on = await run(w, async (by, way) => {
        const p = __k.pane(); p.scrollTop = Math.round(p.scrollHeight * 0.6); await __k.two(); await __k.two();
        const key = __k.shown()[3][0], row = () => document.querySelector(`.us-page li[data-model="${CSS.escape(key)}"]`);
        if (by === "editor") { row().querySelector("button[aria-expanded]").click(); await new Promise((r) => setTimeout(r, 700)); }
        else row().querySelector("[role=switch]").focus({ preventScroll: true });
        const r = await __k.scroll(way, p.scrollTop + 72 * way);
        return { ...r, kept: !!row(), focus: by === "editor" || !!document.activeElement.closest("li[data-model]") && document.activeElement.closest("li[data-model]") === row() };
      }, by, way);
      ok(`${say}: a row kept by its ${by}, read on ${way} a step, none jumped (${J(on)})`, on.jump < jumpOf(w, 60, 0.4) && on.blank <= 0 && on.max <= MOST + 2 && on.kept && on.focus);
    }
  // Searched down to a short list, scrolled to its end, and the search cleared: 50 or fewer rows are 460 again.
  await w.open(PROVIDER, some);
  const grown = await run(w, async (q) => {
    const field = document.querySelector(".us-page input[type=search]"), p = __k.pane();
    const type = async (v) => { field.value = v; field.dispatchEvent(new InputEvent("input", { bubbles: true })); };
    await type(q); await new Promise((r) => setTimeout(r, 300));
    const short = __k.rows().length;
    p.scrollTop = 1e9; await new Promise((r) => setTimeout(r, 600));
    // The page scrolls on by what comes in over the rows read, so it is they that say whether anything moved.
    const at = p.scrollTop, whole = p.scrollHeight, was = new Map(__k.shown().map(([key, top]) => [key, top])); let [bare, moved] = [0, 0];
    const off = () => { const both = __k.shown().filter(([key]) => was.has(key)); return both.length ? Math.max(...both.map(([key, top]) => Math.abs(top - was.get(key)))) : Math.abs(p.scrollTop - at); };
    await type(""); for (let i = 0; i < 6; i++) { await __k.frame(); bare = Math.max(bare, __k.bare()); moved = Math.max(moved, off()); }
    await new Promise((r) => setTimeout(r, 700));
    return { short, at, moved, rested: off(), same: __k.shown().filter(([key]) => was.has(key)).length, now: p.scrollTop, whole, grown: p.scrollHeight, bare, rows: __k.rows().length };
  }, "atlas");
  ok(`${say}: a search's few read to their end and the search cleared, what is read stays where it was (${J(grown)})`, grown.short > 8 && grown.short <= 50 && grown.grown > grown.whole * 3 && grown.bare <= 0 && grown.rows <= MOST && grown.moved < 1.5 && grown.rested < 1.5);
}

/**
 * A switch clicked, then the keyboard's Home and End and the wheel, all by real input: a scroll a script writes hides what the
 * browser does of its own to one it runs. The row clicked stays drawn, so where it stands says how far the page went.
 */
async function pressed(w) {
  const mouse = (type, more = {}) => w.app.send("Input.dispatchMouseEvent", { type, x: w.at.x, y: w.at.y, ...more });
  const key = (name, code) => async () => { for (const type of ["rawKeyDown", "keyUp"]) await w.app.send("Input.dispatchKeyEvent", { type, key: name, code: name, windowsVirtualKeyCode: code }); };
  const wheel = (by) => async () => { for (let i = 0; i < 24; i++) await mouse("mouseWheel", { deltaX: 0, deltaY: by }), await wait(40); };
  const far = 24 * 120;
  for (const [what, act, there] of [["Home", key("Home", 36), (g) => g.top === 0], ["End", key("End", 35), (g) => g.left <= 1], ["the wheel up", wheel(-120), (g) => Math.abs(g.moved - far) < 2], ["the wheel down", wheel(120), (g) => Math.abs(g.moved + far) < 2]]) {
    await w.open(PROVIDER, some);
    const all = [];
    for (let i = 0; i < 6; i++) {
      w.at = await run(w, async () => {
        const p = __k.pane(); p.scrollTop = Math.round(p.scrollHeight * 0.5); await __k.settled();
        window.__on = document.querySelector(`.us-page li[data-model="${CSS.escape(__k.shown()[5][0])}"] [role=switch]`);
        const b = __on.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2, was: __on.getAttribute("aria-checked") };
      });
      await mouse("mouseMoved");
      for (const type of ["mousePressed", "mouseReleased"]) await mouse(type, { button: "left", clickCount: 1 });
      // Safari on a Mac gives a switch clicked no focus.
      const top = await run(w, async (was) => { await __k.two(); window.__click = [__on.getAttribute("aria-checked") !== was, document.activeElement === __on]; __on.focus({ preventScroll: true }); window.__lost = 0; __on.addEventListener("focusout", () => __lost++); return __on.closest("li").getBoundingClientRect().top; }, w.at.was);
      await act();
      all.push(await run(w, async (top) => { await __k.settled(); const p = __k.pane(); return { top: p.scrollTop, left: Math.round(p.scrollHeight - p.clientHeight - p.scrollTop), moved: Math.round((__on.closest("li").getBoundingClientRect().top - top) * 10) / 10, bare: __k.bare(), pressed: __click[0], byClick: __click[1], focus: document.activeElement === __on, lost: __lost }; }, top));
    }
    ok(`${w.d.name} ${w.theme}: a switch clicked, then ${what}: all the way ${all.filter(there).length} of ${all.length} times, the switch keeps the keyboard (${J(all)})`, all.every((g) => there(g) && g.pressed && g.focus && !g.lost && g.bare <= 0));
  }
}

/** Another of the lists: as it opens, and through to its end. */
async function other(w, name, hash, n) {
  await w.open(hash, `document.querySelectorAll('.us-page li[data-model]').length > 8`);
  await run(w, () => void __k.rows()[0].scrollIntoView({ block: "center" }));
  await wait(500);
  await w.same(name);
  await w.shot(name);
  const down = await run(w, () => __k.scroll(160, 1e9));
  const n0 = await run(w, () => __k.rows().at(-1).getAttribute("aria-setsize"));
  ok(`${name} ${w.d.name} ${w.theme}: long enough to be windowed (${n0})`, Number(n0) === n);
  ok(`${name} ${w.d.name} ${w.theme}, ${n} models: ${down.max} rows at most, nothing bare, nothing jumped (${J(down)})`, down.max <= MOST && down.blank <= 0 && down.jump < 1.5 && down.end > n * 40);
  if (MEASURE) return;
  // At its very end, the window made another size and back: each row wraps anew, and the end of the scroll moves by itself.
  const d = w.d;
  for (const to of [d === PHONE ? TABLET : PHONE, d]) {
    await w.frame(to);
    await wait(900);
    const at = await run(w, async () => {
      __k.pane().scrollTop = 1e9;
      for (let i = 0; i < 60; i++) await __k.frame();
      let redrawn = 0;
      const o = new MutationObserver((l) => (redrawn += l.length));
      o.observe(__k.rows()[0].parentElement, { subtree: true, childList: true, attributes: true });
      for (let i = 0; i < 30; i++) await __k.frame();
      o.disconnect();
      const last = __k.rows().at(-1);
      return { rows: __k.rows().length, bare: __k.bare(), redrawn, last: last.getAttribute("aria-posinset"), seen: last.getBoundingClientRect().top < innerHeight };
    });
    ok(`${name} ${d.name} ${w.theme}: at its end and made ${to.name} size, it comes to rest there (${J(at)})`, at.rows <= MOST && at.bare <= 0 && !at.redrawn && at.last === `${n}` && at.seen);
  }
}

const provided = (w, name, on, harnesses) => w.hub("api_provider.add", { name, label: name, preset: "custom", base_url: w.stand.url("long"), wire: "openai_compatible", models: Object.fromEntries(long().slice(0, on).map((m) => [m, ""])), harnesses, verify: true, key: "demo-key" });
const listedAll = (w, name) => () => Object.keys(w.rows("account").find((a) => a.name === name)?.catalog?.models ?? {}).length === N;
const EACH = [DESK, TABLET, PHONE].filter((d) => !arg("only") || d.name === arg("only")).flatMap((d) => ["dark", "light"].map((theme) => [d, theme]));

await world("provider_model_picker", async (w) => {
  const router = await routerStandIn(long());
  try {
    await w.hub("harness.add", { name: "pi", version: "latest" });
    await provided(w, "OpenRouter", 12, ["pi"]);
    await w.settle("460 listed", listedAll(w, "OpenRouter"));
    // Rows of three heights: some with what the model can do on a line of its own.
    for (const m of long().filter((_, i) => i % 23 === 5)) await w.hub("account.set_model", { account: "OpenRouter", model: m, caps: { supports_tools: true, supports_reasoning: true, supports_vision: true, context_window: 200000 } });
    await w.hub("harness.set_auth", { harness: "pi", mode: "api", provider: "OpenRouter" });
    for (const [d, theme] of EACH) {
      await w.frame(d, theme);
      await provider(w);
    }
    if (!MEASURE) {
      if (!arg("only") || arg("only") === DESK.name) await w.frame(DESK, "dark"), await pressed(w);
      // The size with most of a row on one line, so those that say what they can do are taller at every size.
      await w.frame(DESK, "dark");
      const order = await listedIn(w);
      ok(`all ${order.length} listed in order`, order.length === N && order.every(Boolean));
      const tall = order.filter((_, i) => Math.floor(i / 60) % 2 === 1);
      for (let i = 0; i < tall.length; i += 8) await Promise.all(tall.slice(i, i + 8).map((m) => w.hub("account.set_model", { account: "OpenRouter", model: m, caps: { supports_tools: true, supports_reasoning: true, supports_vision: true, context_window: 200000 } })));
      for (const [d, theme] of EACH.filter(([, theme]) => theme === "dark")) {
        await w.frame(d, theme);
        await grouped(w);
      }
    }
    await w.hub("pill_router.connect", { url: router.url });
    await w.settle("pill-router synced", () => Object.keys(w.rows("workspace")[0]?.pill_router?.models ?? {}).length === N);
    for (const [d, theme] of EACH) {
      await w.frame(d, theme);
      await other(w, "router", "#/settings/models/provider/router", N);
    }
  } finally {
    router.close();
  }
});
// A harness's page lists those turned on, which a provider serves at most 200 of.
for (const [name, features, on] of [["harness", "provider_model_picker", 200], ["sources", "provider_model_picker,multi_source_harnesses", 150]])
  await world(features, async (w) => {
    await w.hub("harness.add", { name: "pi", version: "latest" });
    await provided(w, "OpenRouter", on, ["pi"]);
    await w.settle("460 listed", listedAll(w, "OpenRouter"));
    await w.hub("harness.set_auth", { harness: "pi", mode: "api", provider: "OpenRouter" });
    for (const [d, theme] of EACH) {
      await w.frame(d, theme);
      await other(w, name, "#/settings/models/pi", on);
    }
  });

writeFileSync(join(out, "facts.json"), J(facts, null, 1));
writeFileSync(join(out, "times.json"), J(times, null, 1));
console.log(`times in ms (Dark, Light)${SLOW > 1 ? `, the processor ${SLOW} times slower` : ""}:`);
for (const [what, ms] of Object.entries(times)) console.log(`  ${what}: ${ms.join(", ")}`);
console.log(failures.length ? `${failures.length} failed` : "all held");
process.exit(failures.length ? 1 : 0);
